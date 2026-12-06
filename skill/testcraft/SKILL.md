---
name: testcraft
description: Test the user's boards with the testcraft command - write a test suite from what a board must do (supply, firmware, radio, sensors) with limits for every measurement, write a keyword library for their jig or instruments in any language, run the suite in CI or on the production jig, read a failed run's report and log, and tell from the history whether a unit has passed for an application. Use when the user asks for a production test, a CI test on real hardware, a test for a jig, "test this board", to check why a unit failed, or whether a board has been tested.
---

# TestCraft: one test for CI and for the jig

`testcraft` runs a suite and keeps the record; deciding what must be measured, and the limits, is yours and the
user's. Read [docs/suites.md](../../docs/suites.md) once for the format; `testcraft help` for the commands.

## 1. A suite for a board

Ask, or read from the schematic and the firmware, what the board must do in its application, and turn each into a
measurement with a limit. Not "the radio works" but "the gateway hears at least 80 % of 20 frames".

- `tests APP`: the application, not the board. The same board with other firmware is another suite.
- Every value goes through `check` with a limit and a unit. A limit from the datasheet or a measurement of good
  units, and say which in a comment.
- The unit's chip id early in `setup` (`unit ${uid}`), so every run is kept under it.
- Stage tags, the most useful thing you can propose. CI stages build on each other (commit < merge < nightly <
  release; a test runs in its stage and every later one), production and burn-in stand alone:
  - `commit`: seconds to a few minutes, every push. Boots, answers, right version, supply sane: a smoke test.
  - `merge`: the hardware tests of what a branch touches, minutes.
  - `nightly`: the slow and the long ones: cold boots, every button, timing over minutes, camera checks.
  - `release`: everything, the tests that need a person at the board too.
  - `production`: what a finished unit must show on the jig, fast, every board; nothing a person must watch.
  - `burn-in`: hours or days, for leaks, drift and rare resets.
  Propose the split with one line of reason each, in plain words; the user decides. Keep commit fast: a slow
  commit stage teaches people to skip it.
- Parts fitted on some units only are `option`s and their tests `when OPTION`.
- `input firmware` and a `check ${fw} == ${firmware}`: the unit runs what was flashed.

Comment generously, for a reader new to testing (docs/suites.md, Comments): a block at the top saying what the
suite tests; above every `test`, why it is there and what a failure would point to on the board; beside every
`check`, where its limit comes from; above steps that are not obvious, what they do. Plain words, no jargon.

`testcraft check SUITE.tc` before anything is run; it names the line and what is wrong, then hints at missing
descriptions and limit sources: fix those too.

**Design as an outsider.** Tests designed by whoever wrote the firmware check what the code does, not what the
board must do, and share its blind spots. If you have written or read the firmware in this session, do not
design the tests yourself: start a fresh agent (a subagent) and give it only the requirements, the datasheets,
the schematic and `testcraft keywords` (what the jig can do), never the firmware source. It writes the tests and
limits; you check the suite with `testcraft check` and show it to the user. Record it in the suite:
`designed-by  independent agent` (or the person) and a `requirements` line for each source. A test that needs
the code to be understood (an internal register, a log line) is fine, but say so in its comment.

**Except in a proof of concept.** When the user is trying an idea fast, or the suite has a `poc` line, develop
and test from the code yourself, quickly, no subagent: a `poc  WHY` line at the top marks it. Comments still
help. POC runs never make a unit "passed", and production and release runs refuse a POC suite.

**From POC to the first production revision.** When the idea works and boards are going to be made, offer it:
remove `poc`, add `revision  1`, and have a fresh agent design the tests from the requirements (above); the POC
tests may hint at what to measure, the limits come from the requirements, stricter than the POC's. Finish with
`testcraft check --strict SUITE.tc`: it must pass before `--stage production` runs. A changed test or limit later
is the next revision.

**When there are no requirements.** Often there is no time or money for an outsider, and no requirements for the
tests: the customer decides, not you. Then keep the tests, recommend once and do not press, and record the truth:
`designed-by  the firmware's developers, from the code` and `requirements  none defined (the customer's choice)`,
for imported Robot Framework runs `--designed-by` and `--requirements`. The source of the tests is always said.

When the user asks for tests (the TestCraft view has a button that asks you), read the suite, the board, its
firmware and libraries, and propose the missing tests (designed as an outsider, above): what each asks, its limit and where the limit comes from,
its stage. Explain testing words when you use them; the user may be new to them. Write nothing into the suite
before the user says yes.

## 2. A library for the jig

A library is a program answering one JSON line per call (docs/suites.md "Libraries"), in whatever language drives
the jig. Keep one keyword to one action, return the measured value as text with no unit, put what helps a person in
`log`, and on failure return `error` with what went wrong and where ("no supply on TP3"), never just "failed".
[examples/fake-jig.py](../../examples/fake-jig.py) is the smallest one.

## 3. Running

```sh
testcraft run board.tc --set firmware=node-1.4.0                                  # CI bench
testcraft run board.tc --stage production --option temp --set firmware=node-1.4.0 --station jig-1
```

When the bench is shared through a queue (`TESTCRAFT_QUEUE` is set, or the user has one), never run on it
directly: wrap the run in `testcraft hold --bench NAME --what "why" -- testcraft run ...`, which waits its turn and
lets go at the end. Runs and series can also be added from the history page (docs/queue.md).

The exit code is the number of failed tests. Show the user the report path; when a test failed, read
`output.json` (or the log) and say which value missed which limit, and what that points to on the board.

## 4. Has this unit passed?

```sh
testcraft unit UID --tests APP
```

Tell the user exactly what it says: passed or failed, where and when, earlier failures, and "untested for APP" when
the unit was only tested with another application. A unit that failed before and passes now is worth a second
look; say so.

## Rules

- Never loosen a limit to make a unit pass without the user deciding it, and record why in the suite.
- Never edit or prune the history.
