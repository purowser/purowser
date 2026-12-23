"""What ``view()`` and ``screenshot()`` give: the list and the bytes they always were, with the rest of the answer on them."""

import base64
import copy
import pickle
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from purowser import Node, Picture, View  # noqa: E402

TREE = {
    "state": "s:1.0.a",
    "viewport": [1280, 700, 0, 40],
    "nodes": [{"ref": 3, "role": "button", "name": "Buy", "state": {"enabled": True}, "box": [1, 2, 30, 20], "ops": ["click"]}],
    "truncated": True,
    "outline": ["Coffees"],
}
SHOT = {"media_type": "image/png", "width": 2, "height": 1, "data": base64.b64encode(b"\x89PNG..").decode(),
        "state": "s:1.0.a", "viewport": [1280, 700, 0, 40]}


class Answers(unittest.TestCase):
    def test_a_view_is_a_list_with_the_answer_on_it(self):
        view = View(TREE)
        self.assertEqual([n.name for n in view], ["Buy"])
        self.assertIsInstance(view[0], Node)
        self.assertIsInstance(view, list)
        self.assertEqual((view.state, view.viewport, view.truncated, view.outline),
                         ("s:1.0.a", [1280, 700, 0, 40], True, ["Coffees"]))
        self.assertIs(view.answer, TREE)
        # What an answer leaves out has its plain value.
        self.assertEqual((view.still_changing, view.still_loading, view.challenge), (False, None, None))
        bare = View({"state": "s", "nodes": [], "truncated": False})
        self.assertEqual((list(bare), bare.viewport, bare.outline), ([], [], []))

    def test_a_picture_is_bytes_with_what_it_shows_on_it(self):
        picture = Picture.of(SHOT)
        self.assertEqual(picture, b"\x89PNG..")
        self.assertIsInstance(picture, bytes)
        self.assertEqual((picture.media_type, picture.width, picture.height), ("image/png", 2, 1))
        moved = Picture.of({k: v for k, v in SHOT.items() if k != "state"})
        self.assertIsNone(moved.state)

    def test_both_can_be_copied_and_kept(self):
        for value, field in ((View(TREE), "outline"), (Picture.of(SHOT), "state")):
            for again in (copy.copy(value), copy.deepcopy(value), pickle.loads(pickle.dumps(value))):
                self.assertEqual(again, value)
                self.assertIs(type(again), type(value))
                self.assertEqual(getattr(again, field), getattr(value, field))


if __name__ == "__main__":
    unittest.main()
