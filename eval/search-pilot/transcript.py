"""Reads one `claude -p --output-format stream-json --verbose` transcript."""
import json
import re


def _text(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return '\n'.join(part.get('text', '') for part in content if isinstance(part, dict))
    return ''


def read(path):
    """Return the session's setup, tool calls with their output, and final result."""
    init, result, calls, by_id = {}, {}, [], {}
    for line in path.read_text().splitlines():
        if not line.strip():
            continue
        event = json.loads(line)
        kind = event.get('type')
        if kind == 'system' and event.get('subtype') == 'init':
            init = event
        elif kind == 'assistant':
            for part in event['message'].get('content', []):
                if part.get('type') == 'tool_use':
                    call = dict(name=part['name'], input=part.get('input') or {}, output='', error=False)
                    by_id[part['id']] = call
                    calls.append(call)
        elif kind == 'user':
            content = event['message'].get('content')
            for part in content if isinstance(content, list) else []:
                if isinstance(part, dict) and part.get('type') == 'tool_result' and part.get('tool_use_id') in by_id:
                    call = by_id[part['tool_use_id']]
                    call['output'] = _text(part.get('content'))
                    call['error'] = bool(part.get('is_error'))
        elif kind == 'result':
            result = event
    return dict(init=init, result=result, calls=calls)


def summarize(session, source, superseded=None):
    """Counts that come straight from the transcript. No model reads anything."""
    result, calls = session['result'], session['calls']
    usage = result.get('usage') or {}
    tokens = {key: int(usage.get(key) or 0) for key in
              ('input_tokens', 'cache_creation_input_tokens', 'cache_read_input_tokens', 'output_tokens')}
    shell = [call for call in calls if call['name'] == 'Bash']
    commands = [call['input'].get('command', '') for call in shell]
    reads = [call['input'].get('file_path', '') for call in calls if call['name'] == 'Read']
    outputs = '\n'.join(call['output'] for call in calls)

    def count(pattern):
        return sum(bool(re.search(pattern, command)) for command in commands)

    answer = result.get('result') or ''
    # The agent opened the doc when it named the path in a command or read it.
    opened = any(source in text for text in commands + reads)
    return dict(
        completed=bool(result) and result.get('subtype') == 'success' and not result.get('is_error'),
        answer=answer,
        **tokens,
        # The Codex pilot's two token figures, rebuilt from Claude's four counts.
        gross=sum(tokens.values()),
        uncached=tokens['input_tokens'] + tokens['cache_creation_input_tokens'] + tokens['output_tokens'],
        cost_usd=float(result.get('total_cost_usd') or 0),
        turns=int(result.get('num_turns') or 0),
        api_seconds=round((result.get('duration_api_ms') or 0) / 1000, 3),
        denials=len(result.get('permission_denials') or []),
        shell_commands=len(shell),
        read_calls=len(reads),
        tool_calls=len(calls),
        rg_commands=count(r'\brg\s'),
        search_commands=count(r'\bply\s+search\b'),
        context_commands=count(r'\bply\s+context\b'),
        node_commands=count(r'\bnode\s'),
        cited=int(source in answer),
        cited_superseded=int(bool(superseded) and superseded in answer),
        source_seen=int(source in outputs or opened),
        source_opened=int(opened),
        eval_spec_seen=int('eval-agent-context' in outputs),
        key_source=session['init'].get('apiKeySource', ''),
        model=session['init'].get('model', ''),
        cli=session['init'].get('claude_code_version', ''),
        tools=','.join(session['init'].get('tools') or []),
    )
