"""A loopback test engine. Emits synthetic data only. No external dependencies."""

import json
import os
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, data, mime="application/json"):
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.end_headers()
        self.wfile.write(json.dumps(data).encode() if mime == "application/json" else data)

    def do_GET(self):
        if self.path.startswith("/api/history/"):
            key = self.path.split("/")[-1]
            if self.server.key != key or time.monotonic() < self.server.ready:
                return self.reply({})
            return self.reply({key: {
                "status": {"completed": not self.server.cancelled},
                "outputs": {"12": {"images": [{"filename": "preview.mp4"}]}},
            }})
        if self.path == "/api/queue":
            return self.reply({"queue_running": [[0, self.server.key]], "queue_pending": []})
        if self.path.startswith("/api/view?filename=preview.mp4&subfolder=ServeShiftAI&type=output"):
            return self.reply(b"testftypfixture", "video/mp4")
        self.send_response(200 if self.path == "/health" else 503)
        self.end_headers()

    def do_POST(self):
        if self.path in ("/api/prompt", "/api/interrupt", "/v1/responses", "/v1/embeddings"):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            if self.path == "/api/prompt":
                self.server.key = body["prompt_id"]
                self.server.ready = time.monotonic() + 1.2
                self.server.cancelled = False
                return self.reply({"prompt_id": self.server.key, "number": 1})
            if self.path == "/api/interrupt":
                self.server.cancelled = self.server.key == body["prompt_id"]
                return self.reply({})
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
    ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Fixture).serve_forever()
