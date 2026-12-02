"""ALL-IN-ONE notebook bridge: runs notebook cells when ipykernel is not installed.

Protocol (one JSON object per line):
  stdin   {"op": "execute", "id": "<cell id>", "code": "..."} | {"op": "interrupt"} | {"op": "shutdown"}
  stdout  {"type": "ready"}
          {"type": "status", "state": "busy" | "idle"}
          {"type": "output", "id": ..., "output": <nbformat output object>}
          {"type": "done", "id": ..., "execution_count": n, "ok": true | false}
Only the standard library is required; matplotlib figures and rich reprs are used when the
objects provide them.
"""

import ast
import base64
import io
import json
import os
import queue
import signal
import sys
import threading
import traceback
import _thread

_real_stdout = sys.stdout
_send_lock = threading.Lock()


def send(message):
    with _send_lock:
        _real_stdout.write(json.dumps(message) + "\n")
        _real_stdout.flush()


class Stream(io.TextIOBase):
    """Forwards writes as nbformat stream outputs of the running cell, a line at a time."""

    def __init__(self, name):
        self.name = name
        self.cell = None
        self.buffer = ""

    def writable(self):
        return True

    def write(self, text):
        if text and self.cell is not None:
            self.buffer += text
            cut = self.buffer.rfind("\n") + 1
            if cut:
                self.emit(self.buffer[:cut])
                self.buffer = self.buffer[cut:]
        return len(text)

    def flush(self):
        if self.buffer and self.cell is not None:
            self.emit(self.buffer)
        self.buffer = ""

    def emit(self, text):
        send({"type": "output", "id": self.cell, "output": {"output_type": "stream", "name": self.name, "text": text}})


def mime_bundle(value):
    data = {"text/plain": repr(value)}
    for method, mime in (("_repr_html_", "text/html"), ("_repr_markdown_", "text/markdown"),
                         ("_repr_latex_", "text/latex"), ("_repr_svg_", "image/svg+xml"),
                         ("_repr_png_", "image/png"), ("_repr_jpeg_", "image/jpeg")):
        fn = getattr(value, method, None)
        if not callable(fn):
            continue
        try:
            out = fn()
        except Exception:
            continue
        if out is None:
            continue
        if isinstance(out, tuple):
            out = out[0]
        if isinstance(out, bytes):
            out = base64.b64encode(out).decode("ascii")
        data[mime] = out
    return data


def flush_figures(cell):
    plt = sys.modules.get("matplotlib.pyplot")
    if plt is None:
        return
    for num in plt.get_fignums():
        fig = plt.figure(num)
        buf = io.BytesIO()
        fig.savefig(buf, format="png", bbox_inches="tight")
        send({"type": "output", "id": cell, "output": {
            "output_type": "display_data",
            "data": {"image/png": base64.b64encode(buf.getvalue()).decode("ascii"), "text/plain": repr(fig)},
            "metadata": {},
        }})
    plt.close("all")


def interrupt():
    """KeyboardInterrupt in the running cell, also inside blocking calls such as sleep."""
    if os.name == "posix":
        os.kill(os.getpid(), signal.SIGINT)
    else:
        _thread.interrupt_main()


def main():
    os.environ.setdefault("MPLBACKEND", "Agg")
    stdout, stderr = Stream("stdout"), Stream("stderr")
    sys.stdout, sys.stderr = stdout, stderr
    namespace = {"__name__": "__main__"}
    jobs = queue.Queue()
    count = 0
    running = threading.Event()

    def reader():
        for line in sys.stdin:
            try:
                msg = json.loads(line)
            except ValueError:
                continue
            op = msg.get("op")
            if op == "interrupt":
                if running.is_set():
                    interrupt()
            elif op == "shutdown":
                jobs.put(None)
                return
            elif op == "execute":
                jobs.put(msg)
        jobs.put(None)

    threading.Thread(target=reader, daemon=True).start()
    send({"type": "ready"})
    while True:
        try:
            job = jobs.get()
        except KeyboardInterrupt:
            continue
        if job is None:
            break
        cell = job.get("id")
        count += 1
        stdout.cell = stderr.cell = cell
        send({"type": "status", "state": "busy"})
        ok = True
        try:
            running.set()
            tree = ast.parse(job.get("code", ""), "<cell>", "exec")
            last = None
            if tree.body and isinstance(tree.body[-1], ast.Expr):
                last = ast.Expression(tree.body.pop().value)
            exec(compile(tree, "<cell>", "exec"), namespace)
            stdout.flush()
            stderr.flush()
            if last is not None:
                value = eval(compile(last, "<cell>", "eval"), namespace)
                if value is not None:
                    namespace["_"] = value
                    send({"type": "output", "id": cell, "output": {
                        "output_type": "execute_result", "execution_count": count,
                        "data": mime_bundle(value), "metadata": {},
                    }})
            flush_figures(cell)
        except BaseException as exc:  # noqa: BLE001 - report every failure, incl. KeyboardInterrupt
            ok = False
            if isinstance(exc, SystemExit):
                exc = RuntimeError("SystemExit is not allowed in a notebook cell")
            send({"type": "output", "id": cell, "output": {
                "output_type": "error", "ename": type(exc).__name__, "evalue": str(exc),
                "traceback": traceback.format_exception(type(exc), exc, exc.__traceback__),
            }})
        finally:
            running.clear()
            stdout.flush()
            stderr.flush()
            stdout.cell = stderr.cell = None
        send({"type": "done", "id": cell, "execution_count": count, "ok": ok})
        send({"type": "status", "state": "idle"})


if __name__ == "__main__":
    main()
