import importlib.util
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).parents[1] / "check_scraper_registry.py"
spec = importlib.util.spec_from_file_location("registry", SCRIPT)
registry = importlib.util.module_from_spec(spec)
spec.loader.exec_module(registry)


def providers(*ids):
    return {item: {"display_name": item, "api_docs": None} for item in ids}


class RegistryTests(unittest.TestCase):
    def test_valid_addition_removal_and_registration_change(self):
        initial = providers("alpha", "beta")
        actual = registry.validate(initial, {"alpha"}, set(), {"alpha", "all"})
        self.assertEqual([p["id"] for p in actual["providers"]], ["alpha", "beta"])
        changed = providers("alpha", "gamma")
        actual = registry.validate(changed, set(), {"alpha", "gamma"}, {"alpha", "gamma", "all"})
        self.assertEqual([p["registration"] for p in actual["providers"]], ["generic", "generic"])

    def test_duplicate_registration(self):
        with self.assertRaisesRegex(SystemExit, "duplicate custom"):
            registry.validate(providers("alpha"), ["alpha", "alpha"], [], {"alpha", "all"})
        with self.assertRaisesRegex(SystemExit, "duplicate generic"):
            registry.validate(providers("alpha"), [], ["alpha", "alpha"], {"alpha", "all"})
        with self.assertRaisesRegex(SystemExit, "duplicate dispatch"):
            registry.validate(providers("alpha"), ["alpha"], ["alpha"], {"alpha", "all"})

    def test_unknown_dispatch(self):
        with self.assertRaisesRegex(SystemExit, "unknown providers"):
            registry.validate(providers("alpha"), {"missing"}, set(), {"missing", "all"})

    def test_workflow_mismatch(self):
        with self.assertRaisesRegex(SystemExit, "workflow provider options mismatch"):
            registry.validate(providers("alpha"), {"alpha"}, set(), {"all"})

    def test_stale_registry(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "registry.json"
            path.write_text("{}", encoding="utf-8")
            current = registry.validate(providers("alpha"), {"alpha"}, set(), {"alpha", "all"})
            with self.assertRaisesRegex(SystemExit, "scraper/providers.json is stale"):
                registry.check_registry(registry.json.loads(path.read_text()), current)


if __name__ == "__main__":
    unittest.main()
