"""mcp_command without a browser: where it looks for the app, the arguments it builds, and when it refuses."""

import os
import stat
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from purowser import McpCommand, PurowserError
from purowser._common import _mcp_command as _real


def _mcp_command(platform, env_app, home, **options):
    # The system's /Applications stays out of it: a folder under the test's home stands in for it.
    return _real(platform, env_app, home, system_apps=os.path.join(home, "System Applications"), **options)


def bundle(root: str, name: str = "Purowser.app", executable: bool = True) -> str:
    app = os.path.join(root, name)
    macos = os.path.join(app, "Contents", "MacOS")
    os.makedirs(macos)
    path = os.path.join(macos, "purowser-mcp")
    with open(path, "w") as f:
        f.write("#!/bin/sh\n")
    os.chmod(path, stat.S_IRWXU if executable else stat.S_IRUSR | stat.S_IWUSR)
    return app


class McpCommandTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.home = self.tmp.name

    def tearDown(self):
        self.tmp.cleanup()

    def test_the_users_applications_folder_and_only_given_options(self):
        app = bundle(os.path.join(self.home, "Applications"))
        cmd = _mcp_command("darwin", None, self.home)
        self.assertEqual(cmd, McpCommand(os.path.join(app, "Contents", "MacOS", "purowser-mcp"), []))
        self.assertEqual(cmd.to_dict(), {"command": cmd.command, "args": []})
        self.assertEqual(_mcp_command("darwin", "", self.home), cmd, "an empty PUROWSER_APP is unset")

    def test_every_option_becomes_its_argument(self):
        app = bundle(self.home, "Elsewhere.app")
        cmd = _mcp_command("darwin", None, self.home, app=app, agent="my-assistant",
                           profile=os.path.join(self.home, "a profile"), session="s1", tools=["core", "network"],
                           pace="instant", speculative_workflows=True)
        self.assertEqual(cmd.args, ["--agent", "my-assistant", "--profile", os.path.join(self.home, "a profile"),
                                    "--session", "s1", "--tools", "core,network", "--pace", "instant",
                                    "--speculative-workflows"])
        sock = _mcp_command("darwin", None, self.home, app=app, socket=os.path.join(self.home, "pw.sock"), tools="all")
        self.assertEqual(sock.args, ["--socket", os.path.join(self.home, "pw.sock"), "--tools", "all"])

    def test_a_given_app_without_the_server_is_an_error_not_another_copy(self):
        bundle(os.path.join(self.home, "Applications"))
        missing = os.path.join(self.home, "Missing.app")
        for app, env in ((missing, None), (None, missing)):
            with self.assertRaises(PurowserError) as e:
                _mcp_command("darwin", env, self.home, app=app)
            self.assertEqual(e.exception.kind, "unsupported")
            self.assertEqual(e.exception.data["looked_in"], [os.path.join(missing, "Contents", "MacOS", "purowser-mcp")])

    def test_not_installed_says_where_it_looked(self):
        with self.assertRaises(PurowserError) as e:
            _mcp_command("darwin", None, self.home)
        self.assertEqual(e.exception.kind, "unsupported")
        self.assertEqual(len(e.exception.data["looked_in"]), 2)
        self.assertIn("isn't installed", e.exception.message)

    def test_a_server_that_cant_run_doesnt_count(self):
        app = bundle(self.home, executable=False)
        with self.assertRaises(PurowserError):
            _mcp_command("darwin", None, self.home, app=app)

    def test_off_macos_and_a_profile_with_a_socket_are_refused(self):
        app = bundle(self.home)
        with self.assertRaises(PurowserError) as e:
            _mcp_command("linux", None, self.home, app=app)
        self.assertEqual(e.exception.kind, "unsupported")
        with self.assertRaises(PurowserError) as e:
            _mcp_command("darwin", None, self.home, app=app, profile="/p", socket="/s")
        self.assertEqual(e.exception.kind, "invalid_request")


if __name__ == "__main__":
    unittest.main()
