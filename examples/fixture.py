"""A loopback test engine. Emits synthetic data only. No external dependencies."""

import base64
import json
import os
import socketserver
import struct
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class LoopbackServer(ThreadingHTTPServer):
    """Avoid reverse-DNS delays from HTTPServer.server_bind -> socket.getfqdn."""

    def server_bind(self):
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]

SAMPLE_PNG = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
)


def sample_wav():
    pcm = b"\x00\x00\x00\x00"
    header = struct.pack(
        "<4sI4s4sIHHIIHH4sI",
        b"RIFF", 36 + len(pcm), b"WAVE",
        b"fmt ", 16, 1, 1, 24000, 48000, 2, 16,
        b"data", len(pcm),
    )
    return header + pcm


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, data, mime="application/json", status=200):
        self.send_response(status)
        self.send_header("Content-Type", mime)
        self.end_headers()
        self.wfile.write(json.dumps(data).encode() if mime == "application/json" else data)

    def do_GET(self):
        if self.path.startswith("/api/history/"):
            key = self.path.split("/")[-1]
            if self.server.key != key or time.monotonic() < self.server.ready:
                return self.reply({})
            if getattr(self.server, "mode", "mp4") == "png":
                outputs = {"3": {"images": [{"filename": "preview.png", "subfolder": "ServeShiftAI"}]}}
            else:
                outputs = {"12": {"images": [{"filename": "preview.mp4", "subfolder": "ServeShiftAI"}]}}
            return self.reply({key: {
                "status": {"completed": not self.server.cancelled},
                "outputs": outputs,
            }})
        if self.path == "/api/queue":
            return self.reply({"queue_running": [[0, self.server.key]], "queue_pending": []})
        if self.path.startswith("/api/view?filename=preview.mp4&subfolder=ServeShiftAI&type=output"):
            return self.reply(b"testftypfixture", "video/mp4")
        if self.path.startswith("/api/view?filename=preview.png&subfolder=ServeShiftAI&type=output"):
            return self.reply(SAMPLE_PNG, "image/png")
        self.send_response(200 if self.path == "/health" else 503)
        self.end_headers()

    def do_POST(self):
        if self.path in (
            "/api/prompt",
            "/api/interrupt",
            "/v1/responses",
            "/v1/embeddings",
            "/v1/audio/speech",
            "/v1/detections",
        ):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            if self.path == "/api/prompt":
                self.server.key = body["prompt_id"]
                self.server.mode = "png" if "3" in body["prompt"] and "12" not in body["prompt"] else "mp4"
                self.server.ready = time.monotonic() + (0.2 if self.server.mode == "png" else 1.2)
                self.server.cancelled = False
                return self.reply({"prompt_id": self.server.key, "number": 1})
            if self.path == "/api/interrupt":
                self.server.cancelled = self.server.key == body["prompt_id"]
                return self.reply({})
            if self.path == "/v1/audio/speech":
                if "Authorization" in self.headers or body.get("model") != "synthetic":
                    return self.reply({"error": "unexpected upstream payload"}, status=400)
                if body.get("response_format") == "pcm":
                    return self.reply(b"\x00\x00\x01\x00", "audio/pcm")
                return self.reply(sample_wav(), "audio/wav")
            if self.path == "/v1/detections":
                return self.reply({
                    "object": "list",
                    "model": body["model"],
                    "image": {"width": 1, "height": 1},
                    "data": [{"label": "bicycle", "confidence": 0.94,
                              "box": {"x1": 0.0, "y1": 0.0, "x2": 1.0, "y2": 1.0}}],
                    "seen": body,
                    "auth": "Authorization" in self.headers,
                })
            return self.reply({"seen": body, "auth": "Authorization" in self.headers})
        if self.path != "/v1/chat/completions":
            self.send_error(404)
            return
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if body.get("stream"):
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            try:
                for i in range(5):
                    chunk = {"id": "fixture", "object": "chat.completion.chunk",
                             "model": body["model"], "created": 0,
                             "choices": [{"index": 0, "delta": {"content": str(i)},
                                          "finish_reason": None}]}
                    self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
                    self.wfile.flush()
                    time.sleep(0.15)
                self.wfile.write(b"data: [DONE]\n\n")
            except (ConnectionResetError, BrokenPipeError):
                pass
            return
        result = {"id": "fixture", "object": "chat.completion", "created": 0,
                  "model": body["model"], "choices": [{"index": 0,
                  "message": {"role": "assistant", "content": "fixture",
                              "tool_calls": [{"id": "call_1", "type": "function",
                                              "function": {"name": "ping", "arguments": "{}"}}]},
                  "finish_reason": "tool_calls"}],
                  "test": {"seen": body,
                           "fixture_bearer": self.headers.get("Authorization") == "Bearer test-upstream",
                           "fixture_basic": self.headers.get("Authorization") == "Basic YTpi",
                           "fixture_key": self.headers.get("X-API-Key") == "fixture-key", "auth": "Authorization" in self.headers,
                           "secret": "SERVESHIFTAI_ADMIN_TOKEN" in os.environ,
                           "pid": os.getpid()}}
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(result).encode())


if __name__ == "__main__":
    time.sleep(0.15)
    LoopbackServer(("127.0.0.1", int(sys.argv[1])), Fixture).serve_forever()
