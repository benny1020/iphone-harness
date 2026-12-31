#!/usr/bin/env python3
"""Run the local macOS Continuity Camera helper."""
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import select
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time


class ContinuityError(Exception):
    pass


def helper():
    if platform.system() != "Darwin":
        raise ContinuityError("Continuity Camera requires macOS.")
    compiler = shutil.which("swiftc")
    if not compiler:
        raise ContinuityError("The macOS Swift command-line tool is missing.")
    sources = [Path(__file__).with_name("ContinuityCapture.swift"),
               Path(__file__).resolve().parents[1] / "companion/Sources/Capture.swift"]
    plist = plistlib.dumps({
        "CFBundleExecutable": "HarnessContinuity",
        "CFBundleIdentifier": "dev.iphoneharness.continuity",
        "CFBundleName": "iPhone Harness Continuity",
        "CFBundlePackageType": "APPL",
        "NSCameraUsageDescription": "Capture photos or video from your selected iPhone camera.",
        "NSMicrophoneUsageDescription": "Record audio from your selected iPhone microphone.",
        "NSCameraUseContinuityCameraDeviceType": True,
    })
    signature = hashlib.sha256(plist)
    for source in sources:
        signature.update(source.read_bytes())
    cache = Path.home() / ".local/share/iphone-harness/continuity"
    cache.mkdir(mode=0o700, parents=True, exist_ok=True)
    app = cache / (signature.hexdigest()[:16] + ".app")
    executable = Path("Contents/MacOS/HarnessContinuity")
    if (app / executable).is_file():
        return app / executable

    with tempfile.TemporaryDirectory(prefix="build-", dir=cache) as folder:
        staged = Path(folder) / "HarnessContinuity.app"
        path = staged / executable
        path.parent.mkdir(parents=True)
        (staged / "Contents/Info.plist").write_bytes(plist)
        built = subprocess.run([compiler, "-O", "-swift-version", "5", *sources, "-o", path],
                               capture_output=True, timeout=45)
        if built.returncode:
            raise ContinuityError("Could not build the macOS Continuity helper.")
        signed = subprocess.run(["/usr/bin/codesign", "--sign", "-", "--timestamp=none", str(staged)],
                                capture_output=True, timeout=15)
        if signed.returncode:
            raise ContinuityError("Could not sign the local macOS helper.")
        try:
            staged.rename(app)
        except OSError:
            if not (app / executable).is_file():
                raise
    return app / executable


def stop_recording(endpoint):
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as control:
            control.settimeout(2)
            control.connect(str(endpoint))
            control.sendall(b"stop\n")
            if control.recv(8) != b"ok\n":
                raise ContinuityError("The recording process did not acknowledge stop.")
    except OSError as error:
        raise ContinuityError("There is no Continuity recording to stop.") from error


def wait_for_recording(process, control, deadline):
    stopping = False
    while process.poll() is None:
        if time.monotonic() >= deadline:
            raise ContinuityError("Continuity capture timed out.")
        if control is None:
            time.sleep(0.1)
            continue
        readable, _, _ = select.select([control], [], [], 0.15)
        if not readable:
            continue
        with control.accept()[0] as connection:
            connection.settimeout(1)
            try:
                request = connection.recv(8)
                if request != b"stop\n":
                    continue
                if not stopping:
                    process.stdin.write(b"stop\n")
                    process.stdin.flush()
                    stopping = True
                connection.sendall(b"ok\n")
            except OSError:
                continue


def capture(options):
    operation = options["operation"]
    if options.get("camera") == "front":
        raise ContinuityError("The front camera uses the iOS Media companion.")
    destination = Path(options["output"])
    extension = {"photo": ".jpg", "audio": ".m4a", "video": ".mov"}[operation]
    if destination.suffix != extension or os.path.lexists(destination):
        raise ContinuityError(f"Use a new {extension} output file.")
    seconds = options.get("seconds", 10)
    if not 1 <= seconds <= 120:
        raise ContinuityError("Continuity recordings require 1 to 120 seconds.")
    executable = helper()
    endpoint = Path(options["stop_socket"])
    control = None
    bound = False
    try:
        if operation != "photo":
            control = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            control.bind(str(endpoint))
            bound = True
            control.listen(1)
        with tempfile.TemporaryDirectory(prefix=".harness-media-", dir=destination.parent) as folder:
            output = Path(folder) / ("capture" + extension)
            request = {"operation": operation, "seconds": seconds, "microphone": options.get("microphone", False),
                       "path": str(output)}
            with tempfile.TemporaryFile() as errors:
                with subprocess.Popen([executable, "capture"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                                      stderr=errors) as process:
                    try:
                        process.stdin.write(json.dumps(request).encode() + b"\n")
                        process.stdin.flush()
                        wait_for_recording(process, control, time.monotonic() + seconds + 25)
                    finally:
                        if process.poll() is None:
                            process.terminate()
                            try:
                                process.wait(timeout=3)
                            except subprocess.TimeoutExpired:
                                process.kill()
                                process.wait()
                    if process.returncode:
                        errors.seek(0)
                        detail = errors.read(1024).decode(errors="replace").splitlines()
                        message = next((line for line in reversed(detail) if line.startswith(
                            ("Continuity capture failed:", "macOS camera or microphone access", "macOS must expose"))),
                            "Continuity capture failed.")
                        raise ContinuityError(message)
            fd = os.open(output, os.O_RDONLY | os.O_NOFOLLOW)
            with os.fdopen(fd, "rb") as file:
                if os.fstat(file.fileno()).st_size == 0:
                    raise ContinuityError("Continuity capture did not produce media.")
                os.fchmod(file.fileno(), 0o600)
                os.fsync(file.fileno())
            os.link(output, destination)
    finally:
        if control is not None:
            control.close()
        if bound:
            endpoint.unlink(missing_ok=True)


def main():
    options = json.load(sys.stdin)
    operation = options["operation"]
    if operation == "stop":
        stop_recording(Path(options["stop_socket"]))
    elif operation == "status":
        result = subprocess.run([helper(), "status"], capture_output=True, text=True, timeout=10)
        if result.returncode:
            raise ContinuityError("Could not read macOS Continuity media status.")
        print(result.stdout)
        return
    else:
        capture(options)
    print(json.dumps({"ok": True}))


def interrupt(_signal, _frame):
    raise KeyboardInterrupt


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, interrupt)
    try:
        main()
    except KeyboardInterrupt:
        raise SystemExit(130)
    except (ContinuityError, OSError, subprocess.TimeoutExpired) as error:
        print(str(error), file=sys.stderr)
        raise SystemExit(1)
