#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""A made-up jig for the example suite: a keyword library answering one JSON line per call.

A real library drives the jig's power switch, meters and programmer; this one makes up a sensor node.
FAKE_JIG_VDD sets the supply it reports, to see a failing check: FAKE_JIG_VDD=2.91 testcraft run sensor-node.tc
FAKE_JIG_DELAY makes each call take that many seconds, as a real bench does (default 0.3).
"""
import json, os, random, sys, time

random.seed(7)
powered = False
firmware = None


def keyword(name, args):
    global powered, firmware
    if name == "power":
        powered = args[0] == "on"
        return {"log": [f"supply {'on' if powered else 'off'}"]}
    if not powered:
        return {"error": f"{name}: the unit has no power (power on first)"}
    if name == "uid":
        return {"value": "0x2C0033000F51383336343235"}
    if name == "flash":
        firmware = args[0]
        return {"log": [f"wrote {args[0]}, read back, same"]}
    if name == "hello":
        return {"value": firmware or "bootloader"}
    if name == "voltage":
        point = args[0] if args else "?"
        v = float(os.environ.get("FAKE_JIG_VDD", "3.31"))
        return {"value": f"{v:.3f}", "log": [f"{point}: {v:.3f} V"]}
    if name == "current":
        return {"value": f"{random.uniform(1.6, 2.1):.2f}"}
    if name == "radio-frames":
        sent = int(args[0])
        heard = sent - random.randint(0, 2)
        return {"value": f"{100 * heard / sent:.0f}", "log": [f"{heard}/{sent} frames heard"]}
    if name == "temperature":
        return {"value": "21.4"}
    return {"error": f"no keyword {name} in fake-jig"}


DELAY = float(os.environ.get("FAKE_JIG_DELAY", "0.3"))

for line in sys.stdin:
    call = json.loads(line)
    time.sleep(DELAY)
    print(json.dumps(keyword(call["keyword"], call.get("args", []))), flush=True)
