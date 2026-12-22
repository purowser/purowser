"""The skill in the package: read, and the same as the one kept with the browser's code."""

import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".."))

from purowser import Skill, skill, skills_path  # noqa: E402
from purowser._skill import parse_skill  # noqa: E402

CANONICAL = os.path.join(HERE, "..", "..", "..", ".agents", "skills", "purowser", "SKILL.md")


class SkillTests(unittest.TestCase):
    def test_the_package_copy_is_current(self):
        with open(CANONICAL, encoding="utf-8") as f:
            canonical = f.read()
        with open(os.path.join(skills_path(), "purowser", "SKILL.md"), encoding="utf-8") as f:
            self.assertTrue(f.read() == canonical, "purowser/skills/purowser/SKILL.md is stale: run cargo xtask skill")

    def test_the_skill_is_read(self):
        read = skill()
        self.assertIsInstance(read, Skill)
        self.assertEqual(read.name, "purowser")
        self.assertTrue(read.description.startswith("How to do web tasks with the Purowser browser's tools"))
        self.assertTrue(read.text.startswith("# Working in Purowser\n"))
        self.assertNotIn("---", read.text.split("\n")[0])
        self.assertTrue(os.path.isfile(os.path.join(read.path, "SKILL.md")))
        self.assertEqual(os.path.dirname(read.path), skills_path())

    def test_a_head_is_needed(self):
        self.assertEqual(parse_skill("---\nname: a\ndescription: b: c\n---\n\nText\n").description, "b: c")
        for broken in ("Text", "---\nname: a\n", "---\nname: a\n---\nText"):
            with self.assertRaises(ValueError):
                parse_skill(broken)


if __name__ == "__main__":
    unittest.main()
