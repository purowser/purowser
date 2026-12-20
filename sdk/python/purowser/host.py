"""A headless Purowser on a temporary profile, for tests and scripts: ``with Headless() as browser: …``.

The app comes from ``PUROWSER_APP`` (a ``Purowser.app`` bundle; default ``/Applications/Purowser.app``). The
profile, and the engine's data for it, are deleted afterwards.
"""

import os
import shutil
import subprocess
import tempfile
import time
from pathlib import Path
from typing import Optional

from . import Browser
from ._common import app_program


def binary(app: Optional[str] = None) -> Path:
    found = app_program("purowser", app)
    bundle = Path(app or os.environ.get("PUROWSER_APP", "/Applications/Purowser.app"))
    return Path(found) if found else bundle / "Contents" / "MacOS" / "purowser"


class Headless:
    def __init__(self, agent: str = "tests", app: Optional[str] = None, env: Optional[dict] = None):
        self.agent = agent
        self.binary = binary(app)
        self.env = env or {}
        self.profile = Path(tempfile.mkdtemp(prefix="purowser-"))
        self.proc = None
        self.browser: Optional[Browser] = None

    def __enter__(self) -> Browser:
        if not self.binary.exists():
            raise FileNotFoundError(f"no Purowser at {self.binary}: set PUROWSER_APP to the app bundle")
        env = dict(os.environ, PUROWSER_NO_DIALOGS="1", PUROWSER_BACKGROUND="1", **self.env)
        self.proc = subprocess.Popen([str(self.binary), "--profile", str(self.profile), "--headless"], env=env,
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        deadline = time.time() + 20
        while True:
            try:
                self.browser = Browser(agent=self.agent, profile=str(self.profile))
                return self.browser
            except Exception:
                if time.time() > deadline or self.proc.poll() is not None:
                    self.__exit__(None, None, None)
                    raise
                time.sleep(0.2)

    def __exit__(self, *exc) -> None:
        if self.browser:
            try:
                self.browser.close()
            except Exception:
                pass
        if self.proc:
            self.proc.terminate()
            try:
                self.proc.wait(10)
            except subprocess.TimeoutExpired:
                self.proc.kill()
        subprocess.run([str(self.binary), "--profile", str(self.profile), "--remove-data"],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=60)
        shutil.rmtree(self.profile, ignore_errors=True)
