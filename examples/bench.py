# SPDX-License-Identifier: Apache-2.0
"""A made-up bench as a plain Python class, for the Python bridge (testcraft py bench:Bench)."""


class Bench:
    def __init__(self, supply_v=3.3):
        self.supply_v = supply_v
        self.memory = {0x1FFFF7AC: 0x00350016, 0x1FFFF7B0: 0x4830530B, 0x1FFFF7B4: 0x20393557}

    def read_memory(self, address, size=4):
        """A word of the unit's memory."""
        return self.memory.get(address, 0)

    def unit_id(self):
        """The chip's 96-bit id, highest word first."""
        return "0x" + "".join(f"{self.read_memory(0x1FFFF7AC + 4 * i):08x}" for i in (2, 1, 0))

    def supply(self):
        print(f"supply set to {self.supply_v} V")
        return round(self.supply_v * 1.003, 3)

    def status(self):
        return {"boots": 1, "stack_free": 676, "vdda_mv": 3304}

    def broken(self):
        raise TimeoutError("the bench did not answer in 3 s")
