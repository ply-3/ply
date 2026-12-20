//! The SQL adapter, for `.sql` files.
//!
//! One grammar, `tree-sitter-sequel`, reads every file. It targets
//! PostgreSQL and parses most MySQL, MariaDB, and SQLite DDL.
//!
//! The adapter indexes the `CREATE` statements that declare a schema object:
//! tables, with their columns and named table constraints, views and
//! materialized views, functions and procedures, types, and named indexes.
//! A symbol's name comes from the SQL, not the file: `CREATE TABLE
//! billing.invoices` is `billing::invoices`. A name keeps its case as written,
//! without its quotes.
//!
//! A table, a type, or an index is a contract, so its signature hash covers
//! the whole statement. A view, a function, or a procedure has a definition
//! that runs, so its signature leaves out the query or the function body,
//! which the body hash covers.
//!
//! Keyword case and the `AS` before an alias are formatting. Identifier case
//! and quotes are not: in PostgreSQL, `"Amount"` and `amount` are different
//! columns.

use std::ops::Range;
use std::path::Path;

use tree_sitter::Node;

use super::{
    add, flush, root_of, Collector, Emitter, Language, Manifests, Normalization, Pending, Structure,
};
use crate::comment::Comments;

pub struct Sql;

static NORMALIZATION: Normalization = Normalization {
    comment_kinds: &["comment", "marginalia"],
    tuple_kinds: &[],
    open_list_kinds: &[],
    function_kinds: &[],
    function_value_kinds: &[],
    binding_kinds: &[],
    structure: Some(Structure {
        transparent_kinds: &[],
        dropped_leaf_kinds: &[],
        separator_kinds: &[],
    }),
    rewrite: Some(rewrite),
};

impl Language for Sql {
    fn name(&self) -> &'static str {
        "SQL"
    }

    fn comments(&self) -> Comments {
        Comments::Dashes
    }

    fn hash_rules(&self) -> u32 {
        4
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["sql"]
    }

    fn grammar(&self, _ext: &str) -> tree_sitter::Language {
        tree_sitter_sequel::LANGUAGE.into()
    }

    fn normalization(&self) -> &'static Normalization {
        &NORMALIZATION
    }

    /// Empty: a schema object's name comes from the SQL, not from the file.
    fn module_scope(&self, _rel: &Path, _manifests: Option<&mut Manifests<'_>>) -> Vec<String> {
        Vec::new()
    }

    fn collect(&self, root: Node<'_>, cx: &mut Collector<'_>, scope: &mut Vec<String>) {
        let mut pending = Vec::new();
        statements(root, cx, scope, &mut pending);
        flush(cx, pending);
    }
}

fn named_children<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

fn children<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

fn is_comment(node: Node<'_>) -> bool {
    matches!(node.kind(), "comment" | "marginalia")
}

/// Walks the statements of a file, of a `BEGIN; ... COMMIT;` transaction or
/// a block, and of an error. A psql meta-command, such as the `\echo` line at
/// the top of an extension script, is an error that holds the statement after
/// it.
fn statements<'t>(
    node: Node<'t>,
    cx: &mut Collector<'_>,
    scope: &[String],
    pending: &mut Vec<Pending<'t>>,
) {
    for child in named_children(node) {
        match child.kind() {
            "statement" => {
                if let Some(inner) = named_children(child).into_iter().find(|c| !is_comment(*c)) {
                    statement(inner, cx, scope, pending);
                }
            }
            "transaction" | "block" | "ERROR" => statements(child, cx, scope, pending),
            _ => {}
        }
    }
}

fn statement<'t>(
    node: Node<'t>,
    cx: &mut Collector<'_>,
    scope: &[String],
    pending: &mut Vec<Pending<'t>>,
) {
    let keyword = match node.kind() {
        "create_table" => "keyword_table",
        "create_view" | "create_materialized_view" => "keyword_view",
        "create_function" => "keyword_function",
        "create_procedure" => "keyword_procedure",
        "create_type" => "keyword_type",
        "create_index" => "keyword_index",
        _ => return,
    };
    let Some(own) = own_children(node, keyword) else {
        return;
    };
    match node.kind() {
        "create_table" => table(node, own, cx, scope, pending),
        "create_view" => definition(node, own, "view", "create_query", cx, scope, pending),
        "create_materialized_view" => definition(
            node,
            own,
            "materialized_view",
            "create_query",
            cx,
            scope,
            pending,
        ),
        "create_function" => definition(node, own, "function", "function_body", cx, scope, pending),
        "create_procedure" => {
            definition(node, own, "procedure", "procedure_body", cx, scope, pending)
        }
        "create_type" => {
            let Some(name) = object_name(node, cx) else {
                return;
            };
            let body = named_children(node)
                .into_iter()
                .filter(|c| matches!(c.kind(), "enum_elements" | "column_definitions"))
                .collect();
            push(pending, scope, name, "type", node, own, body);
        }
        _ => index(node, own, cx, scope, pending),
    }
}

/// The children of a `CREATE` statement's node that belong to the statement,
/// or `None` when the node joins two statements.
///
/// Error recovery can start a statement's node inside an earlier statement
/// that didn't parse, with an `ERROR` that holds the earlier statement's text
/// up to its `;`. That text isn't part of this statement, so the statement
/// starts after the last `;` before its name.
///
/// A statement then starts with `CREATE`, modifiers such as `OR REPLACE` or
/// `UNIQUE`, and `keyword`, which says what it creates. When it doesn't, the
/// node is not a statement at all: `CREATE OPERATOR = (PROCEDURE = f);
/// CREATE OPERATOR <> (...)` can read as a procedure named `OPERATOR`, and
/// `CREATE OPERATOR CLASS c DEFAULT FOR TYPE t ...` as a type.
fn own_children<'t>(node: Node<'t>, keyword: &str) -> Option<Vec<Node<'t>>> {
    let all = children(node);
    let name_at = (0..all.len())
        .find(|&i| {
            all[i].kind() == "object_reference"
                || u32::try_from(i).is_ok_and(|i| node.field_name_for_child(i) == Some("column"))
        })
        .unwrap_or(all.len());
    let split = (0..name_at)
        .rev()
        .find(|&i| all[i].is_error() && has_semicolon(all[i]));
    let own: Vec<Node<'t>> = match split {
        Some(i) => {
            let inner = children(all[i]);
            let after = inner
                .iter()
                .rposition(|c| has_semicolon(*c))
                .map_or(0, |j| j + 1);
            inner[after..]
                .iter()
                .chain(&all[i + 1..])
                .copied()
                .collect()
        }
        None => all,
    };
    let mut head = own.iter().filter(|c| !is_comment(**c));
    let starts = head.next().is_some_and(|c| c.kind() == "keyword_create");
    let modifiers_then_kind = head
        .take_while(|c| c.kind() != keyword)
        .all(|c| c.kind().starts_with("keyword_") && c.child_count() == 0);
    let has_kind = own.iter().any(|c| c.kind() == keyword);
    (starts && modifiers_then_kind && has_kind).then_some(own)
}

fn has_semicolon(node: Node<'_>) -> bool {
    semicolon(node).is_some()
}

/// The position of the first `;` in `node`.
fn semicolon(node: Node<'_>) -> Option<usize> {
    if node.kind() == ";" {
        return Some(node.start_byte());
    }
    children(node).into_iter().find_map(semicolon)
}

fn push<'t>(
    pending: &mut Vec<Pending<'t>>,
    scope: &[String],
    name: Vec<String>,
    kind: &'static str,
    node: Node<'t>,
    declaration: Vec<Node<'t>>,
    body: Vec<Node<'t>>,
) {
    let mut segments = scope.to_vec();
    segments.extend(name);
    add(
        pending,
        Pending {
            segments,
            kinds: vec![kind],
            is_test: false,
            node,
            declaration,
            body,
            context: Vec::new(),
        },
    );
}

/// A name as written, without the quotes, backticks, or brackets around it.
fn unquoted(text: &str) -> String {
    let quoted = [('"', '"'), ('`', '`'), ('[', ']')]
        .iter()
        .find(|(open, close)| text.len() >= 2 && text.starts_with(*open) && text.ends_with(*close));
    match quoted {
        Some(_) => text[1..text.len() - 1].to_string(),
        None => text.to_string(),
    }
}

/// The segments of the object that a `CREATE` statement declares: its
/// database, schema, and name, as far as the statement gives them.
fn object_name(node: Node<'_>, cx: &Collector<'_>) -> Option<Vec<String>> {
    let reference = named_children(node)
        .into_iter()
        .find(|c| c.kind() == "object_reference")?;
    let segments: Vec<String> = ["database", "schema", "name"]
        .iter()
        .filter_map(|field| reference.child_by_field_name(field))
        .map(|n| unquoted(cx.text(n)))
        .collect();
    let complete = segments.last().is_some_and(|s| !s.is_empty());
    complete.then_some(segments)
}

/// A table, its columns, and its named table constraints. The table's
/// signature covers the whole statement: the nodes in `own` up to its `;`, and
/// the rest of it when error recovery ended the node too early.
fn table<'t>(
    node: Node<'t>,
    mut own: Vec<Node<'t>>,
    cx: &mut Collector<'_>,
    scope: &[String],
    pending: &mut Vec<Pending<'t>>,
) {
    let Some(name) = object_name(node, cx) else {
        return;
    };
    // Recovery can also run the node into the next statement, with an `ERROR`
    // that holds this one's `;`. What follows the `;` isn't part of the table.
    let end = own.iter().copied().find_map(semicolon);
    let within = |n: &Node<'t>| end.is_none_or(|end| n.end_byte() <= end);
    let columns = column_list(&own).filter(within);
    let mut members = Members::default();
    members.visit(&own);
    own.retain(within);
    // `CREATE TABLE t AS SELECT ...` has a query instead of a column list.
    let query = || own.iter().copied().find(|c| c.kind() == "create_query");
    let body = columns.or_else(query).into_iter().collect();
    let first = own.iter().copied().find(|c| !is_comment(*c));
    let (Some(first), Some(last)) = (first, own.last().copied()) else {
        return;
    };
    if let Some(rest) = rest_of_statement(&own, cx.source()) {
        cx.continue_after(last, rest);
    }
    push(pending, scope, name.clone(), "table", first, own, body);

    let mut table_scope = scope.to_vec();
    table_scope.extend(name);
    for member in members.found.into_iter().filter(within) {
        match member.kind() {
            "column_definition" if is_column(member, cx) => {
                member_symbol(member, "column", cx, &table_scope, pending);
            }
            "constraint" => member_symbol(member, "constraint", cx, &table_scope, pending),
            _ => {}
        }
    }
}

/// Finds the columns and the constraints of a table in the nodes of its
/// statement.
///
/// After a constraint that the grammar can't parse, recovery can put the
/// column list in an `ERROR`, and start another list at a `(` inside the
/// constraint. It can also read the words after a column's type as another
/// column. So a member is where SQL puts one, whichever list or error holds its
/// node: directly inside the table's first parentheses, after a `(` or a `,`.
/// The `(base)` of `INHERITS (base)` comes after they close.
#[derive(Default)]
struct Members<'t> {
    found: Vec<Node<'t>>,
    /// The number of parentheses that are open.
    open: i32,
    /// True after a `(` or a `,`, where a member can start.
    starts: bool,
    /// True after the `)` that closes the column list.
    closed: bool,
}

impl<'t> Members<'t> {
    fn visit(&mut self, nodes: &[Node<'t>]) {
        for node in nodes.iter().copied().filter(|n| !is_comment(*n)) {
            match node.kind() {
                "column_definitions" | "constraints" | "ERROR" if node.child_count() > 0 => {
                    self.visit(&children(node));
                    continue;
                }
                "column_definition" | "constraint"
                    if self.starts && self.open == 1 && !self.closed =>
                {
                    self.found.push(node);
                }
                _ => {}
            }
            self.open += opened_parentheses(node);
            self.starts = matches!(node.kind(), "(" | ",");
            self.closed |= node.kind() == ")" && self.open == 0;
        }
    }
}

/// The first column list in `nodes`. After two `EXCLUDE` constraints, recovery
/// can put the table's column list in an `ERROR`, and read the elements of the
/// second constraint as the column list.
fn column_list<'t>(nodes: &[Node<'t>]) -> Option<Node<'t>> {
    nodes.iter().find_map(|node| match node.kind() {
        "column_definitions" => Some(*node),
        "ERROR" => column_list(&named_children(*node)),
        _ => None,
    })
}

/// The source of a `CREATE TABLE` statement after `own`, the nodes that the
/// grammar made for it, or `None` when they hold the whole statement.
///
/// When the grammar can't parse a constraint, such as `EXCLUDE`, recovery can
/// end the table at the constraint's own `)`. The columns after it, and the
/// table options, are then in an error outside the table's node. So is a table
/// option that the grammar doesn't know, such as `TABLESPACE`.
///
/// The statement ends at its `;`. Some dialects, such as T-SQL, don't need
/// one, so without it the next statement outside parentheses, or the end of the
/// file, ends a table that recovery cut off inside its column list. Any other
/// table without a `;` ends with `own`, and `GO` after it isn't part of it.
fn rest_of_statement(own: &[Node<'_>], src: &[u8]) -> Option<Range<usize>> {
    let last = *own.last()?;
    let start = last.end_byte();
    // Skip the walk for a statement that ends here, as nearly all do.
    if matches!(src[start..].trim_ascii_start().first(), None | Some(b';')) {
        return None;
    }
    let mut open: i32 = own.iter().copied().map(opened_parentheses).sum();
    let cut_off = open > 0;
    let mut has_tokens = false;
    let mut cursor = root_of(last).walk();
    let end = 'walk: loop {
        let node = cursor.node();
        let skipped = is_comment(node);
        if node.start_byte() >= start && !skipped {
            match node.kind() {
                ";" => break node.start_byte(),
                "statement" | "transaction" | "block" if open <= 0 => {
                    break cut_off.then_some(node.start_byte())?;
                }
                "(" => open += 1,
                ")" => open -= 1,
                _ => {}
            }
            has_tokens = true;
        }
        if !skipped && cursor.goto_first_child_for_byte(start).is_some() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                break 'walk cut_off.then_some(src.len())?;
            }
        }
    };
    let end = start + src[start..end].trim_ascii_end().len();
    has_tokens.then_some(start..end)
}

/// False for the words of a table constraint that error recovery reads as a
/// column.
///
/// The grammar can't parse `EXCLUDE USING gist (room WITH =, during WITH &&)`.
/// Recovery reads `EXCLUDE USING` and `during WITH` as columns of the types
/// `USING` and `WITH`. Both are reserved words, so a type has one of these
/// names only in quotes. Without an index method, recovery reads
/// `EXCLUDE (room` as a column with an error after its name. No column has a
/// `(` after its name. When the first item is `CONSTRAINT no_overlap EXCLUDE`,
/// recovery reads a column named `CONSTRAINT`, which is reserved too.
fn is_column(node: Node<'_>, cx: &Collector<'_>) -> bool {
    let is = |field: &str, words: &[&str]| {
        let text = node.child_by_field_name(field).map(|n| cx.text(n));
        text.is_some_and(|text| words.iter().any(|w| text.eq_ignore_ascii_case(w)))
    };
    let reserved = is("custom_type", &["using", "with"]) || is("name", &["constraint"]);
    let called = children(node)
        .into_iter()
        .filter(|c| !is_comment(*c))
        .nth(1)
        .is_some_and(|c| c.is_error() && cx.text(c).starts_with('('));
    !reserved && !called
}

/// How many more parentheses `node` opens than it closes.
fn opened_parentheses(node: Node<'_>) -> i32 {
    match node.kind() {
        "(" => 1,
        ")" => -1,
        _ => children(node).into_iter().map(opened_parentheses).sum(),
    }
}

/// A column or a named constraint, whose signature is its definition.
fn member_symbol<'t>(
    node: Node<'t>,
    kind: &'static str,
    cx: &Collector<'_>,
    scope: &[String],
    pending: &mut Vec<Pending<'t>>,
) {
    let Some(name) = node.child_by_field_name("name") else {
        return;
    };
    let name = unquoted(cx.text(name));
    if name.is_empty() {
        return;
    }
    push(
        pending,
        scope,
        vec![name],
        kind,
        node,
        vec![node],
        Vec::new(),
    );
}

/// A view, a function, or a procedure: the definition that runs, the child
/// of kind `body_kind`, is the body, and the rest of the statement is the
/// signature.
fn definition<'t>(
    node: Node<'t>,
    own: Vec<Node<'t>>,
    kind: &'static str,
    body_kind: &str,
    cx: &mut Collector<'_>,
    scope: &[String],
    pending: &mut Vec<Pending<'t>>,
) {
    let Some(name) = object_name(node, cx) else {
        return;
    };
    let (body, declaration): (Vec<Node<'t>>, Vec<Node<'t>>) = own
        .into_iter()
        .filter(|c| !is_comment(*c))
        .partition(|c| c.kind() == body_kind);
    push(pending, scope, name, kind, node, declaration, body);
}

/// A named index, under the schema of its table. The grammar puts the
/// index's name in a field named `column`.
fn index<'t>(
    node: Node<'t>,
    own: Vec<Node<'t>>,
    cx: &mut Collector<'_>,
    scope: &[String],
    pending: &mut Vec<Pending<'t>>,
) {
    let Some(name) = node.child_by_field_name("column") else {
        return;
    };
    let name = unquoted(cx.text(name));
    if name.is_empty() {
        return;
    }
    let mut segments: Vec<String> = object_name(node, cx)
        .map(|table| table[..table.len() - 1].to_vec())
        .unwrap_or_default();
    segments.push(name);
    push(pending, scope, segments, "index", node, own, Vec::new());
}

/// Rewrites the tokens that a SQL formatter changes without changing the
/// statement.
fn rewrite(e: &mut Emitter<'_, '_>, node: Node<'_>, field: Option<&str>) -> bool {
    let kind = node.kind();
    if kind.starts_with("keyword_") && node.child_count() == 0 {
        // `FROM invoices AS i` is `FROM invoices i`.
        if kind == "keyword_as" && fills_alias_next(node) {
            return true;
        }
        // `CREATE TABLE` is `create table`.
        if let Some(field) = field {
            e.field(field);
        }
        e.push(e.text(node).to_ascii_lowercase());
        return true;
    }
    // `SUM(x)` is `sum(x)`, and `LANGUAGE SQL` is `LANGUAGE sql`: every
    // dialect folds the case of an unquoted function or language name.
    if kind == "identifier"
        && !e.text(node).starts_with(['"', '`', '['])
        && is_function_or_language_name(node, field)
    {
        if let Some(field) = field {
            e.field(field);
        }
        e.push(e.text(node).to_ascii_lowercase());
        return true;
    }
    // Error recovery can skip text without making a node for it, as the second
    // string in `AS 'MODULE_PATHNAME', 'charge'`. Emitting only the children
    // would leave that text out of the hash. Where an error starts and ends is
    // not emitted: depending on whitespace elsewhere in the file, recovery can
    // put the same token inside or outside it.
    if node.is_error() {
        e.source_range(node, &node.byte_range());
        return true;
    }
    // Outside an error, the grammar makes no node for some tokens when the node
    // around them has other children: the string in `interval '1 day'` and
    // `ENGINE='InnoDB'`, and the number in `COST 100` and `DEFAULT -5`. A keyword
    // hides only a word that its kind implies, the first one in `CHARACTER
    // VARYING`, whose case is formatting.
    if node.child_count() > 0 && !kind.starts_with("keyword_") {
        if let Some(field) = field {
            e.field(field);
        }
        e.open(kind);
        e.children_and_text(node);
        e.close();
        return true;
    }
    false
}

/// True when `node` names the function in a call, or a function's language.
fn is_function_or_language_name(node: Node<'_>, field: Option<&str>) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    match parent.kind() {
        "function_language" => true,
        "object_reference" => {
            field == Some("name") && parent.parent().is_some_and(|p| p.kind() == "invocation")
        }
        _ => false,
    }
}

/// True when the node after `node` in its parent fills the `alias` field.
fn fills_alias_next(node: Node<'_>) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    let position = children(parent).iter().position(|c| c.id() == node.id());
    position
        .and_then(|i| u32::try_from(i + 1).ok())
        .and_then(|i| parent.field_name_for_child(i))
        == Some("alias")
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use crate::{Resolution, SymbolIndex, SymbolRecord};

    fn index(src: &str) -> SymbolIndex {
        SymbolIndex::from_sources(&[("db/schema.sql", src)]).unwrap()
    }

    fn unique<'a>(idx: &'a SymbolIndex, target: &str) -> &'a SymbolRecord {
        match idx.resolve(target) {
            Resolution::Unique(s) => s,
            other => panic!("expected `{target}` to resolve uniquely, got {other:?}"),
        }
    }

    fn hashes(src: &str, target: &str) -> (String, String) {
        let idx = index(src);
        let sym = unique(&idx, target);
        (sym.sig_hash.clone(), sym.body_hash.clone())
    }

    const BASE: &str = r#"
-- CREATE TABLE commented_out (id int);
CREATE TABLE billing.invoices (
  id bigserial PRIMARY KEY,
  amount_cents bigint NOT NULL DEFAULT 0,
  customer_id int REFERENCES customers (id) ON DELETE CASCADE,
  note text DEFAULT 'CREATE TABLE in_a_string (id int)',
  CONSTRAINT amount_positive CHECK (amount_cents >= 0),
  UNIQUE (customer_id, id)
);

CREATE VIEW open_invoices AS
  SELECT i.id, i.amount_cents AS total FROM billing.invoices AS i WHERE i.paid = false;

CREATE MATERIALIZED VIEW daily_totals AS SELECT sum(amount_cents) FROM billing.invoices;

CREATE OR REPLACE FUNCTION add_fee(amount bigint) RETURNS bigint
  LANGUAGE sql IMMUTABLE AS $$ SELECT amount + 30 $$;
CREATE OR REPLACE FUNCTION add_fee(amount numeric) RETURNS numeric
  LANGUAGE sql IMMUTABLE AS $$ SELECT amount + 0.3 $$;

CREATE PROCEDURE archive(cutoff date) LANGUAGE sql AS $$ DELETE FROM billing.invoices WHERE paid $$;

CREATE TYPE invoice_status AS ENUM ('open', 'paid');

CREATE UNIQUE INDEX invoices_customer_idx ON billing.invoices (customer_id);
CREATE INDEX ON billing.invoices (amount_cents);

ALTER TABLE billing.invoices ADD COLUMN paid boolean;
CREATE SEQUENCE invoice_numbers;
INSERT INTO billing.invoices (id) VALUES (1);
"#;

    /// Every `CREATE` statement that declares a schema object must be
    /// anchorable under its SQL name. Text in a comment or a string is not a
    /// declaration, and no other statement is a symbol.
    #[test]
    fn sql_declarations_are_named_by_schema_and_table() {
        let idx = index(BASE);
        let fqns: Vec<(&str, &str)> = idx
            .symbols()
            .iter()
            .map(|s| (s.fqn.as_str(), s.kind.as_str()))
            .collect();
        assert_eq!(
            fqns,
            vec![
                ("billing::invoices", "table"),
                ("billing::invoices::id", "column"),
                ("billing::invoices::amount_cents", "column"),
                ("billing::invoices::customer_id", "column"),
                ("billing::invoices::note", "column"),
                ("billing::invoices::amount_positive", "constraint"),
                ("open_invoices", "view"),
                ("daily_totals", "materialized_view"),
                ("add_fee", "function"),
                ("archive", "procedure"),
                ("invoice_status", "type"),
                ("billing::invoices_customer_idx", "index"),
            ]
        );
        assert!(idx.files_with_syntax_errors().is_empty());
        assert!(idx.symbols().iter().all(|s| !s.is_test));

        // Quotes, backticks, and brackets are not part of a name, and case is.
        let idx = index(
            "CREATE TABLE \"Billing\".\"Invoices\" (\"Amount\" int);\nCREATE TABLE `shop`.`orders` (`id` INT) ENGINE=InnoDB;\n",
        );
        assert_eq!(unique(&idx, "Billing::Invoices::Amount").kind, "column");
        assert_eq!(unique(&idx, "shop::orders::id").kind, "column");
        assert_eq!(idx.resolve("invoices"), Resolution::Missing);
    }

    /// A schema dump next to the migrations declares each table twice.
    /// Picking the first would make `check` depend on file order.
    #[test]
    fn sql_ambiguous_names_are_reported_and_resolved_by_qualifying() {
        let src = "CREATE TABLE invoices (id int);\n";
        let idx = SymbolIndex::from_sources(&[
            ("db/schema.sql", src),
            ("db/migrations/0001_init.sql", src),
        ])
        .unwrap();
        assert!(matches!(idx.resolve("invoices"), Resolution::Ambiguous(v) if v.len() == 2));
        assert_eq!(
            unique(&idx, "db/schema.sql::invoices").file,
            std::path::PathBuf::from("db/schema.sql")
        );
    }

    /// A `[[table:...]]` anchor names a table, a view, or a table's column or
    /// constraint as SQL writes it, with dots. A function, a procedure, a
    /// type, or an index is not a table, and neither is a symbol of another
    /// language with the same name.
    #[test]
    fn table_anchors_name_tables_views_columns_and_constraints_only() {
        let idx = SymbolIndex::from_sources(&[
            ("db/schema.sql", BASE),
            (
                "src/billing.rs",
                "pub struct invoices;\npub fn add_fee() {}\n",
            ),
        ])
        .unwrap();
        let kind = |target: &str| match idx.resolve_table(target) {
            Resolution::Unique(s) => s.kind.clone(),
            other => panic!("expected `{target}` to resolve uniquely, got {other:?}"),
        };
        assert_eq!(kind("billing.invoices"), "table");
        assert_eq!(kind("billing.invoices.amount_cents"), "column");
        assert_eq!(kind("billing.invoices.amount_positive"), "constraint");
        assert_eq!(kind("open_invoices"), "view");
        assert_eq!(kind("daily_totals"), "materialized_view");
        assert_eq!(kind("db/schema.sql::billing.invoices"), "table");
        assert!(matches!(idx.resolve("invoices"), Resolution::Ambiguous(v) if v.len() == 2));
        assert_eq!(kind("invoices"), "table");

        for other in [
            "add_fee",
            "archive",
            "invoice_status",
            "billing.invoices_customer_idx",
        ] {
            assert_eq!(idx.resolve_table(other), Resolution::Missing, "{other}");
            assert_ne!(
                idx.resolve(&crate::dotted_name(other)),
                Resolution::Missing,
                "{other}"
            );
        }
        // Case is part of a SQL name.
        assert_eq!(idx.resolve_table("billing.Invoices"), Resolution::Missing);

        // PostgreSQL lets a table and a function share a name. They are one
        // symbol, which a `table` anchor names because one of its
        // declarations is a table.
        let shared = SymbolIndex::from_sources(&[(
            "db/schema.sql",
            "CREATE TABLE billing.charges (id bigint);\nCREATE FUNCTION billing.charges(x bigint) RETURNS bigint LANGUAGE sql AS $$ SELECT x $$;\n",
        )])
        .unwrap();
        match shared.resolve_table("billing.charges") {
            Resolution::Unique(s) => {
                assert_eq!(s.kind, "merged");
                assert_eq!(s.kinds, ["table", "function"]);
            }
            other => panic!("expected one symbol, got {other:?}"),
        }
        assert_eq!(
            unique(&idx, "db/schema.sql::billing::invoices").kinds,
            ["table"]
        );
    }

    /// A column's type, default, and constraints are its contract, so a
    /// change to any of them is signature drift on the column and on its
    /// table. So is a change to a named constraint or an index.
    #[test]
    fn sql_column_changes_are_signature_drift_on_the_column_and_its_table() {
        let column = hashes(BASE, "invoices::amount_cents");
        let table = hashes(BASE, "billing::invoices");
        for (from, to) in [
            ("amount_cents bigint", "amount_cents int"),
            ("NOT NULL DEFAULT 0", "DEFAULT 0"),
            ("DEFAULT 0,", "DEFAULT 1,"),
        ] {
            let changed = BASE.replacen(from, to, 1);
            assert_ne!(
                column.0,
                hashes(&changed, "invoices::amount_cents").0,
                "{to}"
            );
            assert_ne!(table.0, hashes(&changed, "billing::invoices").0, "{to}");
        }
        let check = BASE.replace("amount_cents >= 0", "amount_cents > 0");
        assert_ne!(
            hashes(BASE, "invoices::amount_positive").0,
            hashes(&check, "invoices::amount_positive").0
        );
        assert_ne!(table.0, hashes(&check, "billing::invoices").0);
        let not_unique = BASE.replace("CREATE UNIQUE INDEX", "CREATE INDEX");
        assert_ne!(
            hashes(BASE, "invoices_customer_idx").0,
            hashes(&not_unique, "invoices_customer_idx").0
        );
        // A later `ALTER TABLE` is not part of the table.
        let altered = BASE.replace("ADD COLUMN paid boolean", "ADD COLUMN paid text");
        assert_eq!(table, hashes(&altered, "billing::invoices"));
    }

    /// A view's query and a function's body run, as a function in code does,
    /// so a change to them is body drift. A change to a parameter, the
    /// return type, or an attribute is signature drift.
    #[test]
    fn sql_function_and_view_definitions_are_bodies() {
        let view = hashes(BASE, "open_invoices");
        let query = BASE.replace("i.paid = false", "i.paid = true");
        let changed = hashes(&query, "open_invoices");
        assert_eq!(view.0, changed.0);
        assert_ne!(view.1, changed.1);

        let function = hashes(BASE, "add_fee");
        let body = hashes(&BASE.replace("amount + 30", "amount + 31"), "add_fee");
        assert_eq!(function.0, body.0);
        assert_ne!(function.1, body.1);
        for (from, to) in [
            ("add_fee(amount bigint)", "add_fee(amount int)"),
            ("RETURNS bigint", "RETURNS int"),
            (
                "LANGUAGE sql IMMUTABLE AS $$ SELECT amount + 30",
                "LANGUAGE sql STABLE AS $$ SELECT amount + 30",
            ),
        ] {
            assert_ne!(
                function.0,
                hashes(&BASE.replacen(from, to, 1), "add_fee").0,
                "{to}"
            );
        }
        // Each overload is part of the symbol.
        let overload = BASE.replace("amount + 0.3", "amount + 0.4");
        assert_ne!(function.1, hashes(&overload, "add_fee").1);
    }

    /// SQL formatters change keyword case, whitespace, comments, and the
    /// `AS` before an alias. If any of these registered as drift, every
    /// formatter run would demand a re-ack.
    #[test]
    fn sql_formatting_and_comments_do_not_change_hashes() {
        let reformatted = r#"
/* The invoices. */
create table billing.invoices
(
    id           BIGSERIAL primary key,
    amount_cents BIGINT    not null default 0, -- in cents
    customer_id  INT       references customers (id) on delete cascade,
    note         TEXT      default 'CREATE TABLE in_a_string (id int)',
    constraint amount_positive check (amount_cents >= 0),
    unique (customer_id, id)
);

create view open_invoices as
select i.id,
       i.amount_cents total
  from billing.invoices i
 where i.paid = FALSE;

create materialized view daily_totals as
select SUM(amount_cents) from billing.invoices;

create or replace function add_fee(amount BIGINT) returns BIGINT
    language SQL immutable
as $$
    select amount + 30
$$;
create or replace function add_fee(amount NUMERIC) returns NUMERIC language SQL immutable as $$ select amount + 0.3 $$;
"#;
        assert!(index(reformatted).files_with_syntax_errors().is_empty());
        for target in [
            "billing::invoices",
            "invoices::amount_cents",
            "invoices::amount_positive",
            "open_invoices",
            "daily_totals",
            "add_fee",
        ] {
            assert_eq!(
                hashes(BASE, target),
                hashes(reformatted, target),
                "{target}"
            );
        }
    }

    /// Normalizing keyword case and aliases must not hide a change to an
    /// identifier, a literal, an operator, or an alias name.
    #[test]
    fn sql_token_changes_are_drift() {
        let view = |src: &str| hashes(src, "open_invoices").1;
        let base = view(BASE);
        for (from, to) in [
            ("AS total", "AS sum_total"),
            ("i.paid = false", "i.paid <> false"),
            ("i.amount_cents AS total", "i.\"Amount_cents\" AS total"),
            ("i.amount_cents AS total", "i.AMOUNT_CENTS AS total"),
            (
                "billing.invoices AS i WHERE i.paid",
                "billing.invoices AS j WHERE i.paid",
            ),
        ] {
            assert_ne!(base, view(&BASE.replacen(from, to, 1)), "{from} -> {to}");
        }
        // An unquoted function name folds to lowercase in every dialect, and
        // a quoted one doesn't.
        let call =
            |name: &str| hashes(&format!("CREATE VIEW v AS SELECT {name}(x) FROM t;"), "v").1;
        assert_eq!(call("lower"), call("LOWER"));
        assert_ne!(call("\"Lower\""), call("\"LOWER\""));
        assert_ne!(call("lower"), call("upper"));
        let table = |src: &str| hashes(src, "billing::invoices").0;
        assert_ne!(
            table(BASE),
            table(&BASE.replace(
                "'CREATE TABLE in_a_string (id int)'",
                "'create table in_a_string (id int)'"
            ))
        );
    }

    /// The `\echo ... \quit` line at the top of a PostgreSQL extension
    /// script, and the `\restrict` line at the top of a recent pg_dump, are
    /// psql meta-commands, not SQL. Their syntax error holds the statement
    /// after them, which must still be indexed.
    #[test]
    fn sql_statements_after_a_psql_meta_command_are_indexed() {
        let src = "\\echo Use \"CREATE EXTENSION money\" to load this file. \\quit\n\nCREATE FUNCTION earth() RETURNS float8\nLANGUAGE SQL IMMUTABLE PARALLEL SAFE\nRETURN '6378168'::float8;\n\nCREATE FUNCTION moon() RETURNS float8 LANGUAGE SQL RETURN 1737.4;\n";
        let idx = index(src);
        assert!(!idx.files_with_syntax_errors().is_empty());
        assert_eq!(unique(&idx, "earth").kind, "function");
        assert_eq!(unique(&idx, "moon").kind, "function");
        let changed = src.replace("'6378168'", "'6371000'");
        assert_ne!(hashes(src, "earth").1, hashes(&changed, "earth").1);
    }

    /// True when tree-sitter reads `src` with a node of `kind` that holds an
    /// `ERROR` with a `;`: one node across two statements.
    fn joins_statements(src: &str, kind: &str) -> bool {
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_sequel::LANGUAGE.into())
            .unwrap();
        let tree = parser.parse(src, None).unwrap();
        let mut stack = vec![tree.root_node()];
        while let Some(node) = stack.pop() {
            let mut cursor = node.walk();
            let kids: Vec<_> = node.children(&mut cursor).collect();
            if node.kind() == kind
                && kids
                    .iter()
                    .any(|c| c.is_error() && super::has_semicolon(*c))
            {
                return true;
            }
            stack.extend(kids);
        }
        false
    }

    /// Error recovery can start a statement's node inside an earlier
    /// statement that didn't parse. The earlier statement's text must not
    /// reach the symbol's hashes, or an edit to one statement, or a
    /// formatter run, drifts the next. And a node that takes what it creates
    /// from one statement and its name from the next is not a symbol.
    #[test]
    fn sql_statements_joined_by_error_recovery_are_split_at_the_semicolon() {
        let function = "CREATE FUNCTION money_same(money_key, money_key, internal)\nRETURNS internal\nAS 'MODULE_PATHNAME'\nLANGUAGE C IMMUTABLE STRICT;\n";
        let class = |storage: &str| {
            format!("CREATE OPERATOR CLASS money_ops\nDEFAULT FOR TYPE money_t USING gist\nAS\n\tOPERATOR\t1\t<  ,\n\tOPERATOR\t3\t=  ,\n\tFUNCTION\t1\tmoney_consistent (internal, money_t, int2, oid, internal),\n\tFUNCTION\t2\tmoney_union (internal, internal),\n\tSTORAGE\t\t\t{storage};\n\n{function}")
        };
        let alone = hashes(function, "money_same");
        for storage in ["money_key", "money_key_v2"] {
            let joined = class(storage);
            assert!(joins_statements(&joined, "create_function"), "{storage}");
            assert_eq!(alone, hashes(&joined, "money_same"), "{storage}");
        }
        // A table's line is its own, not the line of the statement before it.
        let joined =
            class("money_key").replace(function, "-- The rooms.\nCREATE TABLE rooms (id int);\n");
        assert!(joins_statements(&joined, "create_table"));
        let line = joined.lines().count();
        assert_eq!(unique(&index(&joined), "rooms").line, line);

        let operators = "CREATE OPERATOR !~~ (\n    PROCEDURE = money_not_like,\n    LEFTARG   = money_t,\n    RIGHTARG  = text,\n    NEGATOR   = ~~,\n    RESTRICT  = nlikesel,\n    JOIN      = nlikejoinsel\n);\n\nCREATE OPERATOR !~~* (\n    PROCEDURE = money_not_like,\n    LEFTARG   = money_t,\n    RIGHTARG  = text,\n    NEGATOR   = ~~*,\n    RESTRICT  = nlikesel,\n    JOIN      = nlikejoinsel\n);\n\nCREATE FUNCTION first_word(money_t, text, int) RETURNS text AS $$\n    SELECT (regexp_split_to_array($1::text, $2))[$3];\n$$ LANGUAGE sql IMMUTABLE STRICT;\n";
        assert!(joins_statements(operators, "create_procedure"));
        let idx = index(operators);
        assert_eq!(idx.resolve("OPERATOR"), Resolution::Missing);
    }

    /// The grammar can't parse an `EXCLUDE` constraint, and error recovery
    /// reads its words and its elements as columns. A column that isn't in the
    /// table must not be a symbol. An element that names a real column must not
    /// reach that column's hash, or adding the column to a constraint drifts
    /// it. The real columns before the constraint must still be symbols.
    #[test]
    fn sql_exclusion_constraint_elements_are_not_columns() {
        let columns = "id bigint PRIMARY KEY,\n  room int NOT NULL,\n  during tstzrange,\n  starts_at timestamptz,\n  price numeric(10, 2) DEFAULT 0,\n  ends_at timestamptz";
        let table = |members: &str| format!("CREATE TABLE room_bookings (\n  {members}\n);\n");
        let symbols = |src: &str| -> Vec<(String, String)> {
            index(src)
                .symbols()
                .iter()
                .filter(|s| s.fqn != "room_bookings")
                .map(|s| (s.fqn.clone(), s.sig_hash.clone()))
                .collect()
        };
        let without = table(columns);
        assert!(index(&without).files_with_syntax_errors().is_empty());
        let real = symbols(&without);
        assert_eq!(real.len(), 6);

        let constraints = [
            "EXCLUDE USING gist (room WITH =, during WITH &&)",
            "exclude using gist (room with =, during with &&) where (price > 0)",
            // The elements of these aren't all a name before `WITH`.
            "EXCLUDE USING gist (room WITH =, tstzrange(starts_at, ends_at) WITH &&)",
            "EXCLUDE USING gist (during WITH &&, room gist_int4_ops WITH =)",
            // Without an index method, and with a name.
            "EXCLUDE (room WITH =)",
            "CONSTRAINT no_overlap EXCLUDE USING gist (during WITH &&, room WITH =)",
        ];
        for constraint in constraints {
            let last = table(&format!("{columns},\n  {constraint}"));
            assert!(
                !index(&last).files_with_syntax_errors().is_empty(),
                "{constraint}: the grammar parses it, so this test needs another one"
            );
            assert_eq!(symbols(&last), real, "{constraint}");

            // Recovery ends the column list at the constraint's `)`, so the
            // columns after it are lost. None is invented.
            let middle = table(&format!("{columns},\n  {constraint},\n  note text"));
            assert_eq!(symbols(&middle), real, "{constraint}, then a column");
        }

        // With two constraints, recovery can start another column list at the
        // second one's `(`. The table's own list is then inside an error.
        let three = "id bigint PRIMARY KEY,\n  room int NOT NULL,\n  during tstzrange NOT NULL";
        let two = "EXCLUDE USING gist (room WITH =, during WITH &&), EXCLUDE USING gist (id WITH =, during WITH &&)";
        let real = symbols(&table(three));
        assert_eq!(real.len(), 3);
        assert_eq!(symbols(&table(&format!("{three},\n  {two}"))), real);

        // Nor is a word that only looks like the start of a column: the first
        // word of a named constraint, a word after a column's type, or a
        // parent table. Recovery can also run a table's node into the next
        // statement, whose columns belong to another table.
        let first = "CONSTRAINT no_overlap EXCLUDE USING gist (during WITH &&)";
        let overlap = "EXCLUDE USING gist (room WITH =, during WITH &&) WHERE (room > 0)";
        for src in [
            table(&format!("{first},\n  {three}")),
            table(&format!("{three},\n  {overlap}")).replace(");\n", ") INHERITS (base);\n"),
            format!(
                "{}CREATEx TABLE rooms (name text);\n",
                table(&format!("{three},\n  {overlap},\n  note text"))
            ),
        ] {
            let found = symbols(&src);
            assert!(found.iter().all(|s| real.contains(s)), "{src}{found:?}");
        }

        // The constraint is part of the table's contract.
        let signature = |operator: &str| {
            let constraint = format!("EXCLUDE USING gist (room WITH {operator}, during WITH &&)");
            hashes(
                &table(&format!("{columns},\n  {constraint}")),
                "room_bookings",
            )
            .0
        };
        assert_ne!(signature("="), signature("<>"));
    }

    /// Copies of `src` with an `x` after one word that ends in `range`, each
    /// with the position of the `x`.
    fn word_edits(src: &str, range: Range<usize>) -> Vec<(usize, String)> {
        let in_word = |at: usize| {
            let byte = src.as_bytes().get(at);
            byte.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        };
        range
            .filter(|&at| in_word(at) && !in_word(at + 1))
            .map(|at| (at + 1, format!("{}x{}", &src[..=at], &src[at + 1..])))
            .collect()
    }

    /// Asserts that every edit to `rest`, the end of the statement that
    /// creates `room_bookings`, is drift on that table and on nothing else,
    /// and that an edit to `next`, the statements after it, isn't.
    fn assert_table_covers(head: &str, rest: &str, next: &str) {
        let src = format!("{head}{rest};\n\n{next}");
        let end = head.len() + rest.len();
        let table_and_others = |src: &str| {
            let (table, others): (Vec<SymbolRecord>, Vec<SymbolRecord>) = index(src)
                .symbols()
                .iter()
                .filter(|s| !s.fqn.starts_with("room_bookings::"))
                .cloned()
                .partition(|s| s.fqn == "room_bookings");
            let others: Vec<[String; 4]> = others
                .into_iter()
                .map(|s| [s.fqn, s.sig_hash, s.body_hash, s.text_hash])
                .collect();
            (table[0].clone(), others)
        };
        let (table, others) = table_and_others(&src);
        assert_eq!(table.end_line, src[..end].lines().count(), "{src}");
        let alone: Vec<[String; 4]> = index(next)
            .symbols()
            .iter()
            .map(|s| [&s.fqn, &s.sig_hash, &s.body_hash, &s.text_hash].map(String::clone))
            .collect();
        assert_eq!(others, alone, "{src}");

        let comment = src
            .find("--")
            .map_or(0..0, |at| at..at + src[at..].find('\n').unwrap_or_default());
        for (at, edited) in word_edits(&src, head.len()..end) {
            let (after, others_after) = table_and_others(&edited);
            assert_eq!(
                table.sig_hash == after.sig_hash,
                comment.contains(&(at - 1)),
                "{edited}"
            );
            assert_ne!(table.text_hash, after.text_hash, "{edited}");
            assert_eq!(others, others_after, "{edited}");
        }
        for (_, edited) in word_edits(&src, end..src.len()) {
            let (after, _) = table_and_others(&edited);
            assert_eq!(table.sig_hash, after.sig_hash, "{edited}");
            assert_eq!(table.body_hash, after.body_hash, "{edited}");
        }
    }

    /// Error recovery usually ends a table's node at the `)` of an `EXCLUDE`
    /// constraint, and leaves the rest of the statement in an error outside the
    /// node. A schema change there must be drift on the table, or `ply check`
    /// passes on it. The text hash must change too, or an upgrade that changes
    /// the hash rules carries the change over as unchanged code. The statement
    /// ends at its `;`, so an edit to the next one is not drift on the table.
    #[test]
    fn sql_edits_after_an_exclusion_constraint_drift_the_table() {
        let overlap = "EXCLUDE USING gist (room WITH =, during WITH &&)";
        let columns = "id bigint PRIMARY KEY,\n  room int NOT NULL,\n  ";
        let constraints = [
            format!("{columns}{overlap}"),
            format!("{columns}{overlap} WHERE (room > 0)"),
            format!("{columns}CONSTRAINT no_overlap {overlap}"),
            format!("{columns}EXCLUDE (room WITH =)"),
            format!("{columns}{overlap},\n  {overlap}"),
            format!("{columns}{overlap},\n  price int,\n  {overlap}"),
            overlap.to_string(),
        ];
        let rests = [
            ",\n  during tstzrange NOT NULL,\n  note text\n)",
            ",\n  owner int REFERENCES people (id) ON DELETE CASCADE, -- who; when\n  note text DEFAULT 'a;b',\n  price numeric(10, 2) CHECK (price > 0),\n  CONSTRAINT one UNIQUE (room, owner)\n) WITH (fillfactor = 70)",
            ",\n  note text\n) PARTITION BY RANGE (during) TABLESPACE fast",
        ];
        // The grammar can't parse the first statement of the second group.
        let nexts = [
            "CREATE TABLE rooms (id int, name text);\nCREATE VIEW open AS SELECT id FROM rooms;\n",
            "CREATE DOMAIN cents AS bigint;\nCREATE TABLE rooms (id int, name text);\n",
        ];
        for constraint in &constraints {
            for rest in rests {
                for next in nexts {
                    let head = format!("CREATE TABLE room_bookings (\n  {constraint}");
                    assert_table_covers(&head, rest, next);
                }
            }
        }
    }

    /// A statement without a `;` ends at the next statement or at the end of
    /// the file. A table that recovery cut off inside its column list still
    /// goes on until there, so a change to its last columns is drift. A table
    /// whose node is whole doesn't: T-SQL scripts put `GO` after it, and what
    /// follows `GO` is another statement.
    #[test]
    fn sql_tables_without_a_semicolon_end_where_they_end() {
        let table = |src: &str| {
            let idx = index(src);
            let table = unique(&idx, "room_bookings").clone();
            (table.sig_hash, table.text_hash, table.end_line)
        };
        let cut_off = "CREATE TABLE room_bookings (\n  room int,\n  EXCLUDE USING gist (room WITH =),\n  note text\n)";
        let (sig, text, end_line) = table(cut_off);
        assert_eq!(end_line, 5);
        let edited = table(&cut_off.replace("note text", "note int"));
        assert_ne!((&sig, &text), (&edited.0, &edited.1));
        assert_eq!((sig, text, 5), table(&format!("{cut_off};\n")));

        let whole = "CREATE TABLE room_bookings (\n  room int,\n  note text\n)";
        for after in [
            "\nGO\n",
            "\nGO\nPRINT 'done'\nGO\n",
            "\nCREATE UNIQUE INDEX by_room ON room_bookings (room);\n",
            "\n-- The end.\n",
        ] {
            assert_eq!(table(whole), table(&format!("{whole}{after}")), "{after}");
        }
        // A comment before the `;` isn't a reason to change the text hash.
        assert_eq!(table(whole), table(&format!("{whole} -- The end.\n;\n")));
    }

    /// A column is directly inside the table's own parentheses, after a `(` or
    /// a `,`. Recovery also reads a distribution key and a template placeholder
    /// as columns. They must not add a column to the table, or reach the hash
    /// of the real column that they name.
    #[test]
    fn sql_words_outside_the_column_list_are_not_columns() {
        let columns = |src: &str| -> Vec<(String, String)> {
            let idx = index(src);
            let columns = idx.symbols().iter().filter(|s| s.kind == "column");
            columns
                .map(|s| (s.fqn.clone(), s.sig_hash.clone()))
                .collect()
        };
        let plain = "CREATE TABLE room_bookings (\n  room int,\n  note text\n);\n";
        let real = columns(plain);
        assert_eq!(real.len(), 2);
        for src in [
            plain.replace(");", ") SORTKEY (room text);"),
            plain.replace("  note", "  ${PREFIX} text,\n  note"),
        ] {
            assert!(!index(&src).files_with_syntax_errors().is_empty(), "{src}");
            assert_eq!(columns(&src), real, "{src}");
        }
    }

    /// `exclude` is a column name that PostgreSQL accepts, and a quoted
    /// `"using"` or `"with"` is a type name that it accepts. The rule for
    /// `EXCLUDE` constraints must not drop a column that uses one.
    #[test]
    fn sql_columns_that_look_like_an_exclusion_constraint_are_kept() {
        let src = "CREATE TABLE rules (\n  exclude boolean,\n  \"EXCLUDE\" text,\n  a \"using\",\n  b \"WITH\",\n  price numeric(10, 2) CHECK ((price) > (0)),\n  c text\n);\n";
        let idx = index(src);
        assert!(idx.files_with_syntax_errors().is_empty());
        let columns: Vec<&str> = idx
            .symbols()
            .iter()
            .filter(|s| s.kind == "column")
            .map(|s| s.fqn.trim_start_matches("rules::"))
            .collect();
        assert_eq!(columns, ["exclude", "EXCLUDE", "a", "b", "price", "c"]);
    }

    /// The grammar makes no node for some strings, numbers, and names, even in
    /// SQL that it parses, when the node around them has other children. They
    /// hold a retention period, a storage engine, or a default value, so a
    /// change to one must be drift, or `ply check` passes on it.
    #[test]
    fn sql_text_that_the_grammar_gives_no_node_is_hashed() {
        let view = |query: &str| format!("CREATE VIEW v AS SELECT {query} FROM t;\n");
        let sql = |body: &str| {
            format!("CREATE FUNCTION f(a int) RETURNS int LANGUAGE sql AS $$ SELECT {body} $$;\n")
        };
        let function = |attributes: &str| {
            format!("CREATE FUNCTION f(a int) RETURNS int LANGUAGE sql {attributes} AS $$ SELECT a $$;\n")
        };
        let table = |options: &str| format!("CREATE TABLE t (a int) {options};\n");
        let column = |default: &str| format!("CREATE TABLE t (a int, b text DEFAULT {default});\n");

        // The statement with each value, the symbol, and whether the change
        // is to its signature. Otherwise it's to its body.
        let cases = [
            (
                view("interval '1 day'"),
                view("interval '2 days'"),
                "v",
                false,
            ),
            (
                view("interval $$1 day$$"),
                view("interval $$2 days$$"),
                "v",
                false,
            ),
            (
                view("DATE '2020-01-01'"),
                view("DATE '2021-01-01'"),
                "v",
                false,
            ),
            (
                view("timestamptz '2020-01-01 00:00'"),
                view("timestamptz '2020-01-01 01:00'"),
                "v",
                false,
            ),
            (view("a + -5"), view("a + -6"), "v", false),
            (view("@limit"), view("@offset"), "v", false),
            (
                view("'a' /* and */ 'b'"),
                view("'a' /* and */ 'c'"),
                "v",
                false,
            ),
            (
                sql("now() - interval '1 day'"),
                sql("now() - interval '2 days'"),
                "f",
                false,
            ),
            (function("COST 100"), function("COST 200"), "f", true),
            (function("ROWS 10"), function("ROWS 20"), "f", true),
            (
                table("ENGINE='InnoDB'"),
                table("ENGINE='MyISAM'"),
                "t",
                true,
            ),
            (table("COMMENT='a'"), table("COMMENT='b'"), "t", true),
            (
                table("TBLPROPERTIES ('owner' = 'me')"),
                table("TBLPROPERTIES ('owner' = 'you')"),
                "t",
                true,
            ),
            (
                table("TBLPROPERTIES ('owner' = 'me')"),
                table("TBLPROPERTIES ('team' = 'me')"),
                "t",
                true,
            ),
            (
                column("DATE '2020-01-01'"),
                column("DATE '2021-01-01'"),
                "t::b",
                true,
            ),
            (column("-5"), column("-6"), "t::b", true),
            (column("-5"), column("-6"), "t", true),
            // Whitespace inside a string is part of its value.
            (
                view("interval '1 day'"),
                view("interval '1  day'"),
                "v",
                false,
            ),
            (table("COMMENT='a b'"), table("COMMENT='a  b'"), "t", true),
        ];
        for (before, after, target, in_signature) in cases {
            for src in [&before, &after] {
                let errors = index(src).files_with_syntax_errors().len();
                assert_eq!(errors, 0, "{src}: this test is about SQL that parses");
            }
            let (old, new) = (hashes(&before, target), hashes(&after, target));
            if in_signature {
                assert_ne!(old.0, new.0, "{before}{after}");
            } else {
                assert_eq!(old.0, new.0, "{before}{after}");
                assert_ne!(old.1, new.1, "{before}{after}");
            }
        }
    }

    /// The text around such a string or number is formatting, as it is around
    /// any other token. `CHARACTER VARYING` is a keyword whose first word has no
    /// node, and the case of a keyword is formatting.
    #[test]
    fn sql_formatting_around_text_without_a_node_does_not_change_hashes() {
        let src = "CREATE TABLE t (a int DEFAULT -5, b CHARACTER VARYING(20)) ENGINE='InnoDB' COMMENT='a b';\nCREATE FUNCTION f(a int) RETURNS int LANGUAGE sql COST 100 AS $$ SELECT now() - interval '1 day' $$;\n";
        let reformatted = "create table t (\n  a int default - 5,\n  b character  varying (20)\n)\nengine = 'InnoDB' -- The engine.\nCOMMENT = /* what */ 'a b'\n;\ncreate function f(a int) returns int language sql\n  cost /* high */\n  100\nas $$\n  select now() - INTERVAL\n    '1 day'\n$$;\n";
        assert!(index(reformatted).files_with_syntax_errors().is_empty());
        for target in ["t", "t::a", "t::b", "f"] {
            assert_eq!(hashes(src, target), hashes(reformatted, target), "{target}");
        }
    }

    /// For each token of `src`, in order, whether it is inside an `ERROR`.
    fn tokens_in_errors(src: &str) -> Vec<bool> {
        fn walk(node: tree_sitter::Node<'_>, in_error: bool, out: &mut Vec<bool>) {
            let in_error = in_error || node.is_error();
            if node.child_count() == 0 {
                out.push(in_error);
            }
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                walk(child, in_error, out);
            }
        }
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_sequel::LANGUAGE.into())
            .unwrap();
        let tree = parser.parse(src, None).unwrap();
        let mut out = Vec::new();
        walk(tree.root_node(), false, &mut out);
        out
    }

    /// Depending on whitespace, error recovery can put the same token inside
    /// or outside an error. If where the error starts and ends reached the
    /// hash, reformatting a file with a syntax error would drift its symbols.
    #[test]
    fn sql_error_boundaries_that_move_with_whitespace_are_not_hashed() {
        let aligned = "CREATE TYPE money_key (\n\tINTERNALLENGTH = 4,\n\tINPUT  = money_key_in,\n\tOUTPUT = money_key_out\n);\n";
        let one_line = "CREATE TYPE money_key ( INTERNALLENGTH = 4, INPUT = money_key_in, OUTPUT = money_key_out );\n";
        assert!(!index(aligned).files_with_syntax_errors().is_empty());
        assert_ne!(tokens_in_errors(aligned), tokens_in_errors(one_line));
        assert_eq!(hashes(aligned, "money_key"), hashes(one_line, "money_key"));
        let changed = one_line.replace("= 4", "= 8");
        assert_ne!(hashes(aligned, "money_key"), hashes(&changed, "money_key"));
    }

    /// Tree-sitter can skip text inside a syntax error without making a node
    /// for it. In a C function, that text is the linked symbol's name, so it
    /// must still reach the hash.
    #[test]
    fn sql_text_skipped_inside_a_syntax_error_is_hashed() {
        let c = |symbol: &str| {
            format!("CREATE FUNCTION charge(int) RETURNS int AS 'MODULE_PATHNAME', '{symbol}' LANGUAGE C STRICT;\n")
        };
        let idx = index(&c("charge"));
        assert!(!idx.files_with_syntax_errors().is_empty());
        let (a, b) = (
            hashes(&c("charge"), "charge"),
            hashes(&c("charge_v2"), "charge"),
        );
        assert_ne!(a, b);
        // Whitespace inside the skipped text is still formatting.
        let spaced = c("charge").replace("', '", "',   '");
        assert_eq!(a, hashes(&spaced, "charge"));

        // A PL/pgSQL body is a syntax error, and its function is still a
        // symbol whose body hash covers every token.
        let plpgsql = |v: &str| {
            format!("CREATE FUNCTION touch() RETURNS trigger AS $$\nBEGIN\n  NEW.updated_at := {v};\n  RETURN NEW;\nEND;\n$$ LANGUAGE plpgsql;\n")
        };
        let (a, b) = (
            hashes(&plpgsql("now()"), "touch"),
            hashes(&plpgsql("clock_timestamp()"), "touch"),
        );
        assert_eq!(a.0, b.0);
        assert_ne!(a.1, b.1);
    }
}
