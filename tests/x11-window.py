# Copyright 2027 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

"""Check one Administration window under a fresh Xvfb display. Save no pixels."""
import os
from pathlib import Path
import subprocess
import sys
import time

from Xlib import X, display, protocol


def rendered_window(screen, pid):
    for window in screen.screen().root.query_tree().children:
        owner = window.get_full_property(screen.intern_atom("_NET_WM_PID"), X.AnyPropertyType)
        if not owner or owner.value[0] != pid:
            continue
        if window.get_attributes().map_state != X.IsViewable:
            continue
        title = window.get_full_property(screen.intern_atom("_NET_WM_NAME"), X.AnyPropertyType)
        if not title or title.value.rstrip(b"\0") != b"RustyHistorian Administration":
            continue
        # A mapped, blank surface can exist before the first successful frame.
        bounds = window.get_geometry()
        if bounds.width < 400 or bounds.height < 200:
            continue
        image = window.get_image(0, 0, 400, 200, X.ZPixmap, 0xffffffff)
        if image and len(set(image.data)) > 32:
            return window
    return None


def check():
    if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted" or os.geteuid() == 0:
        raise RuntimeError("Run as the hosted test user under Xvfb")
    if Path(sys.argv[1]).name != "rustyhistorian-admin":
        raise ValueError("Expected Administration")
    screen = display.Display()
    app = subprocess.Popen(sys.argv[1:])
    try:
        deadline = time.monotonic() + 40
        while time.monotonic() < deadline:
            if app.poll() is not None:
                raise RuntimeError(f"Administration exited before rendering ({app.returncode})")
            window = rendered_window(screen, app.pid)
            if window:
                window.send_event(protocol.event.ClientMessage(
                    window=window, client_type=screen.intern_atom("WM_PROTOCOLS"),
                    data=(32, [screen.intern_atom("WM_DELETE_WINDOW"), X.CurrentTime, 0, 0, 0])))
                screen.flush()
                if app.wait(timeout=20) != 0:
                    raise RuntimeError("Administration did not close normally")
                print("Verified X11 Administration frame and normal close")
                return
            time.sleep(0.25)
        raise TimeoutError("No visible Administration frame")
    finally:
        if app.poll() is None:
            app.kill()
            app.wait()
        screen.close()


if __name__ == "__main__":
    check()
