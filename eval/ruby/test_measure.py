"""python3 -B -m unittest discover -s eval/ruby"""

import tempfile
import unittest
from pathlib import Path

if __package__:
    from . import measure
else:
    import measure


class Stability(unittest.TestCase):
    def test_only_nonempty_logs_surface(self):
        with tempfile.TemporaryDirectory() as d:
            out = Path(d)
            (out / "scratch").mkdir()
            (out / "scratch/default.stderr").touch()
            log = "scratch/different.stderr"
            (out / log).write_text("loop")
            self.assertEqual(measure.diagnostics(out), [log])

    def test_denominator_follows_original_keys_outside_either_error_set(self):
        files = set("abcdef")
        old = {(p, "M"): ("s", "b") for p in files}
        new = dict(old)
        new["a", "M"] = "x", "y"
        new["b", "M"] = "s", "y"
        del new["c", "M"]
        new["c", "N"] = "s", "b"
        del new["e", "M"]
        new["f", "N"] = "s", "b"
        row = measure.compare(measure.Index(files, {"e"}, old),
                              measure.Index(files, {"f"}, new), set("acdefg"))
        self.assertEqual(row["counts"], dict(unchanged=1, signature=1, body_only=1,
                                              missing=1, added=1))
        self.assertEqual(row["percent"]["unchanged"], 25)
        self.assertEqual(row["keys"]["missing"], [("c", "M")])
        self.assertEqual(row["excluded_files"], ["e", "f"])
        self.assertEqual(row["excluded_original_symbols"], 2)
        self.assertEqual(row["excluded_variant_symbols"], 2)
        self.assertEqual(row["edited_indexed"], 5)
        self.assertEqual(row["edited_comparable"], 3)
        # b drifted without an edit and c was renamed. Only a changed a hash.
        self.assertEqual(row["edited_with_hash_drift"], 1)

    def test_duplicate_keys_cannot_silently_shrink_the_index(self):
        symbol = dict(file="a", fqn="M", sig_hash="s", body_hash="b")
        with self.assertRaises(ValueError):
            measure.index(dict(files=["a"], errors=[], symbols=[symbol, symbol]))


if __name__ == "__main__":
    unittest.main()
