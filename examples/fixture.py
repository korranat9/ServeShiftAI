"""A loopback test engine. Emits synthetic data only. No external dependencies."""

import json
import os
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(200 if self.path == "/health" else 503)
        self.end_headers()

    def do_POST(self):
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
