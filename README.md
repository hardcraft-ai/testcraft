# TestCraft

Keyword-driven tests for the boards you make. One suite, written once and kept with the firmware it tests, runs in
two places: in CI while the board and its firmware are developed, and on the jig when boards are built. Every
measured value is judged against its limit and the reason is given in words ("2.91 V below 3.2 V"), every run is
reported as pages you can open anywhere, and every unit's runs are kept under its chip's own id.

[TestCraft](https://hardcraft.ai/testcraft/) is part of [Hardcraft](https://hardcraft.ai): open bench tools for embedded developers, designed with AI.

> **Status:** early. Suites, keyword libraries in any language, checks with limits, stages and options, the report
> and log pages, JUnit XML and the history per unit work. The plan is in [docs/plan.md](docs/plan.md).

## A suite

```
suite     Sensor node
tests     sensor-node                  # the application under test: a unit passed for it is not passed for another
option    temp      Temperature sensor fitted
input     firmware                     # given at run time: --set firmware=node-1.4.0
library   jig       python3 fake-jig.py

setup
    jig.power      on
    ${uid} =       jig.uid
    unit           ${uid}              # the unit's own chip id, the key of its history
    jig.flash      ${firmware}

test  Supply  [ci production]
    ${vdd} =       jig.voltage    TP3
    check          ${vdd}     3.20 .. 3.40 V
    ${idd} =       jig.current
    check          ${idd}     <= 2.5 mA

test  Temperature sensor  [production]  when temp
    ${t} =         jig.temperature
    check          ${t}       15 .. 35 °C

teardown
    jig.power      off
```

Cells are separated by two or more spaces. The whole format is in [docs/suites.md](docs/suites.md), and the full
example with its made-up jig in [examples/](examples/).

## Use

```sh
sh rakenna.sh                     # or: cd engine && cargo build --release (no dependencies)
testcraft check examples/sensor-node.tc
testcraft run examples/sensor-node.tc --set firmware=node-1.4.0                       # stage ci
testcraft run examples/sensor-node.tc --stage production --option temp \
          --set firmware=node-1.4.0 --station jig-1
testcraft init myorg              # keep every run from now on
testcraft unit 0x2C0033000F51383336343235 --tests sensor-node
testcraft import results/*/output.xml --tests sensor-node   # Robot Framework runs into the history
testcraft web site/               # the history as pages: where each suite stands, every run, every unit
testcraft hold --bench node-bench -- sh ci/run.sh   # one run at a time on a bench, whoever runs it
testcraft help
```

A run writes `report.html` (the verdict at a glance, statistics by tag, every measurement), `log.html` (every step
with its arguments, value, check and time), `junit.xml` for CI servers and `output.json` with everything. The exit
code is the number of failed tests, so CI needs nothing more.

Benches are shared through one queue: runs added from the history page (once, or as a series), CI jobs and people
at the bench all wait their turn, and the page shows who has the bench and what waits. See
[docs/queue.md](docs/queue.md).

## What is different

People who know [Robot Framework](https://robotframework.org)\* will find the shape familiar: plain-text suites,
keywords, setup and teardown, tags, a report and a log. TestCraft is built for hardware:

- **A measurement is not a pass or a fail.** `check` keeps the value, the limit, the unit and the reason. A value out
  of its limit fails the test but the test goes on, so every value of a bad unit is still measured and kept.
- **The unit has an identity.** Runs are kept under the chip's own id, never pruned. A board found in a drawer is
  known by what it did before, and a unit passed for one application is not passed for another.
- **One suite for CI and production.** Stages (`ci`, `production`, `burn-in`) pick the tests; options say what is
  fitted on the unit; inputs say what was flashed.
- **Libraries in any language.** A keyword library is a program that answers one JSON line per call, so the jig's
  own tools, a Python script or a Rust binary serve equally. Nothing is bound to one language's runtime.
- **One small binary.** Rust's standard library only, nothing to install beside it.

\* Robot Framework is a trademark of the Robot Framework Foundation. TestCraft is not affiliated with it; the name is
used only to describe what the format resembles.

## With your own AI assistant

Writing a suite from what a board must do, a library for a jig, and reading a failed run is work for your assistant;
[skill/testcraft/SKILL.md](skill/testcraft/SKILL.md) is written for it, and [AGENTS.md](AGENTS.md) for an assistant
working on this repository.

## Licences

Code is licensed under the [Apache License 2.0](LICENSE). Documentation ([docs/](docs/LICENSE)) is licensed under
CC BY 4.0. The repository contains original work only; see [CONTRIBUTING.md](CONTRIBUTING.md).
