"""Opt-in NVIDIA host tests for restart and failed yield using CPU-only fixtures.

Exercises real process ownership and live scheduling. No model or CUDA workload
is needed. All children and state belong to the temporary test registry.
"""

import json
import sys
import time
import unittest

import gateway


class Recovery(gateway.Gateway):
    def configure(self, program, restart_ms=0):
        self.stop()
        worker = {"executable": sys.executable, "port": 0, "args": ["-c", program]}
        (self.folder / "profiles.json").write_text(json.dumps({"grid": worker}))
        self.start()
        gateway.wait(lambda: self.status()["host"] is not None, 8)
        card = self.status()["host"]["gpus"][0]
        self.assertLessEqual(card["compute_mib"], 256)
        self.catalog = self.status()["catalog"]
        self.catalog["budget"].update(live=True, gpus={card["id"]: 1024})
        chat = self.catalog["services"][0]
        chat.update(queue_ms=800, idle_ms=100)
        chat["resources"].update(gpu_count=1, vram_mib=512, exclusive=True)
        self.catalog["services"].append(dict(
            chat, id="grid", aliases=[], model="", backend="process", stop_ms=250,
            idle=dict(delay_ms=300, restart_ms=restart_ms, preemptible=True)))
        self.assertEqual(self.save(), 200)

    def grid(self):
        return self.status()["services"][1]

    def test_failed_stop_quarantines_until_explicit_pause(self):
        self.configure("import signal,time; signal.signal(signal.SIGTERM,signal.SIG_IGN); time.sleep(30)")
        gateway.wait(lambda: self.grid()["state"] == "ready")
        self.assertEqual(self.chat()[0], 504)
        self.assertEqual(self.grid()["error"], "stop_failed")
        self.assertEqual(self.status()["reserved"], 1)
        self.assertEqual(self.status()["services"][0]["starts"], 0)
        self.cli("pause", "grid")
        gateway.wait(lambda: self.status()["reserved"] == 0)
        gateway.wait(lambda: self.status()["free"]["gpus"] !=
                     dict.fromkeys(self.catalog["budget"]["gpus"], 0))
        self.assertEqual(self.chat()[0], 200)

    def test_crash_backoff_and_pause(self):
        self.configure("import time; time.sleep(0.5)", restart_ms=1200)
        gateway.wait(lambda: self.grid()["error"] == "child_exited")
        time.sleep(.75)
        self.assertEqual(self.grid()["starts"], 1)
        gateway.wait(lambda: self.grid()["starts"] == 2)
        self.cli("pause", "grid")
        gateway.wait(lambda: self.status()["reserved"] == 0)
        time.sleep(2)
        self.assertEqual(self.grid()["starts"], 2)


if __name__ == "__main__":
    cases = [Recovery(name) for name in vars(Recovery) if name.startswith("test_")]
    result = unittest.TextTestRunner(verbosity=2).run(unittest.TestSuite(cases))
    raise SystemExit(not result.wasSuccessful())
