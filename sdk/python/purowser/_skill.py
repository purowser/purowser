"""Purowser's skill: how an agent does web tasks with the browser's tools, as an Agent Skill (a folder that holds
``SKILL.md``: a name and a description in its head, the instructions after it). The file ships in this package; it is
a copy of the one kept with the browser's code."""

from __future__ import annotations

import os
from dataclasses import dataclass

_LIBRARY = os.path.join(os.path.dirname(os.path.abspath(__file__)), "skills")


@dataclass(frozen=True)
class Skill:
    """The skill, read: ``name`` and ``description`` (what a host shows a model so it can decide to load it),
    ``text`` (the instructions), ``path`` (its folder, the one that holds ``SKILL.md``)."""

    name: str
    description: str
    text: str
    path: str


def skills_path() -> str:
    """The folder that holds the skill's folder: what a host that loads skills from folders takes as a path."""
    return _LIBRARY


def skill() -> Skill:
    """Purowser's skill, read from the package."""
    path = os.path.join(_LIBRARY, "purowser")
    with open(os.path.join(path, "SKILL.md"), encoding="utf-8") as f:
        return parse_skill(f.read(), path)


def parse_skill(source: str, path: str = "") -> Skill:
    """A ``SKILL.md``'s head (``key: value`` lines between two ``---`` lines) and the text after it."""
    lines = source.split("\n")
    if not lines or lines[0].strip() != "---":
        raise ValueError("a skill starts with its head, between two --- lines")
    try:
        end = next(i for i, line in enumerate(lines[1:], 1) if line.strip() == "---")
    except StopIteration:
        raise ValueError("a skill's head ends with a --- line") from None
    head = {}
    for line in lines[1:end]:
        key, colon, value = line.partition(":")
        if colon:
            head[key.strip()] = value.strip()
    if not head.get("name") or not head.get("description"):
        raise ValueError("a skill's head names it and describes it")
    return Skill(head["name"], head["description"], "\n".join(lines[end + 1:]).strip() + "\n", path)
