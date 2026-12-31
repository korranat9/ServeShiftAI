"""Opt-in two-card telemetry check. All reservations use synthetic services."""

import copy
import unittest

import gateway


class LiveAdmission(gateway.Gateway):
    def test_two_devices(self):
        gateway.wait(lambda: self.status()["host"] is not None, seconds=8)
        host = self.status()["host"]
        cards = host["gpus"] or []
        self.assertGreaterEqual(len(cards), 2, "Requires two NVIDIA GPUs")
        self.assertGreaterEqual(host["ram_available_mib"], 1024)
        devices = {gpu["id"]: gpu["total_mib"] - 512 for gpu in cards[:2]}
        self.assertEqual(len(devices), 2)
        print("Host threads", host["threads"], "RAM MiB", host["ram_total_mib"])
        for gpu in cards[:2]:
            print(gpu["name"], "total MiB", gpu["total_mib"],
                  "free MiB", gpu["free_mib"], "load %", gpu["utilization"])
        self.catalog["budget"] = dict(live=True, cpu_threads=2, ram_mib=512, gpus=devices)
        services = []
        for index, gpu in enumerate(devices):
            service = copy.deepcopy(self.spec)
            name = f"mock{index}"
            service.update(id=name, aliases=[name], backend="mock", port=0)
            service["resources"].update(ram_mib=128, gpu_ids=[gpu], gpu_count=1,
                                        vram_mib=256, exclusive=True)
            services.append(service)
        self.catalog["services"] = services
        self.assertEqual(self.save(), 200)
        for service in services:
            self.cli("start", service["id"])
        gateway.wait(lambda: all(s["state"] == "ready" for s in self.status()["services"]))
        current = self.status()
        self.assertEqual([s["devices"] for s in current["services"]], [[d] for d in devices])
        self.assertEqual(sum(current["free"]["gpus"].values()), 0)
        self.cli("stop", "mock0")
        gateway.wait(lambda: self.status()["reserved"] == 1)
        self.assertEqual(self.status()["services"][1]["state"], "ready")
        self.cli("stop", "mock1")
        gateway.wait(lambda: self.status()["reserved"] == 0)
        self.assertTrue(all(mb > 0 for mb in self.status()["free"]["gpus"].values()))


if __name__ == "__main__":
    suite = unittest.TestSuite([LiveAdmission("test_two_devices")])
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    raise SystemExit(not result.wasSuccessful())
