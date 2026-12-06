# Suites

A suite is a plain text file (`.tc` by habit) kept with the firmware it tests, so the test changes with the code.
Cells are separated by **two or more spaces or a tab**; a single space belongs to the cell. `#` starts a comment,
at the start of a line or of a cell.

## Settings

Lines that start at the left edge.

| Setting | Meaning |
|---|---|
| `suite  NAME` | The suite's name in the pages. |
| `tests  APP` | **Required.** The application under test, the key of every unit's history. A unit passed for `sensor-node` has not been tested for `sensor-gate`, even on the same board: different firmware tests different parts. |
| `board  NAME` | The board the suite runs on. |
| `designed-by  WHO` | Who designed the tests: best someone other than the firmware's author, such as a fresh agent that never saw the code. Shown in the pages and kept in the history. |
| `poc  [WHY]` | A proof of concept: tests written quickly from the code by its developer (person or AI), no outsider and no requirements needed. Runs are kept and marked; a unit with only POC passes is not "passed" for the application. Take the line out, and have the tests designed by an outsider, when it becomes a product. |
| `revision  NAME` | The tests' revision: `1`, `2`, `B`. Kept with every run, and a unit's verdict names it. |
| `requirements  WHAT` | What the tests were designed from: a requirement document, a datasheet section, the spec. One line each; several lines add up. |
| `option  NAME  [description]` | Something fitted on some units only (a sensor, a variant). Given at run time with `--option NAME`. |
| `input  NAME..` | Values the run must be given with `--set NAME=VALUE`: the firmware flashed, the serial to write. They become `${NAME}`. |
| `library  NAME  COMMAND` | A keyword library: the command that starts it, in the suite's folder. Its keywords are `NAME.keyword`. |
| `setup`, `teardown` | The steps under them run before the first test and after the last. A failed setup fails every test; teardown always runs. |
| `test  NAME  [tags..]  when OPTION  repeat N` | A test. Tags in brackets; `ci`, `production` and `burn-in` are stages. `when OPTION` runs it only when the option is fitted. `repeat N` runs it N times, as the tests NAME 1 .. NAME N: written once, each round judged on its own (four cold boots). |

## Comments

A suite is read by people who did not write it: the operator at the jig, the next developer, the auditor. Its
comments are part of it and appear in the TestCraft view, report.html, log.html and `testcraft show --json`.

| Where the comment is | What it describes |
|---|---|
| The block at the top of the file, before the first setting | The suite: what it tests, on what, how to run it. |
| The block just above `test` (no blank line between), and indented comments just under it | The test: why it is there, what a failure tells about the board. |
| An indented comment above a step, or a comment at the end of the step's line | The step. On a `check` line: where the limit comes from. |

A comment starts with `#`; at the end of a line it needs two spaces (or a tab) before it, like any cell. A blank
line ends a comment block, so a comment that belongs to nothing can be kept apart.

```
# Is the power right? A wrong voltage points to the regulator or a solder fault.
test  Supply  [commit production]
    ${vdd} =       jig.voltage    TP3            # TP3 is the 3.3 V rail
    check          ${vdd}     3.20 .. 3.40 V     # regulator datasheet 6.1: 3.3 V ±3 %
```

## From a proof of concept to production

1. **Proof of concept.** `poc  WHY` at the top. The developer (or the AI) writes quick tests from the code. Runs are
   kept, marked, and never make a unit "passed". `--stage production` and `release` refuse a POC suite.
2. **First production revision.** Take the `poc` line out and add `revision  1`. The tests are designed again by an
   outsider from the requirements (`designed-by`, `requirements`); the POC tests may show what is worth measuring,
   but the limits come from the requirements. Every test says why it is there and every check where its limit
   comes from.
   When there are no requirements and no one to design the tests again, which is the customer's choice, the
   tests stay as they are and the suite says so plainly; that is enough for production:
   ```
   designed-by   the firmware's developers, from the code
   requirements  none defined for the tests (the customer's choice, 2026-12)
   ```
   The pages and the history then show every result for what it is. `testcraft import` takes the same with
   `--designed-by` and `--requirements` for Robot Framework runs.
3. **Later revisions.** A changed limit or test is a new revision; old runs keep the revision they ran.

`testcraft check --strict` checks what production and release runs require: no `poc`, a designer and requirements,
a description for the suite and for every test, a source for every limit. A production or release run checks the
same before it starts.

`testcraft check` gives hints (not errors) for a suite without a description, a test without one, a check whose
limit has no source and a suite that does not say who designed it from what.

## Steps

Indented lines under `setup`, `test` or `teardown`: a keyword and its arguments, each in its own cell.

```
    ${vdd} =       jig.voltage    TP3
    check          ${vdd}     3.20 .. 3.40 V
```

`${name} =` in front keeps the keyword's value in a variable. `${name}` anywhere in a cell is replaced by its value;
a variable that has no value fails the step. When the value is JSON, a part of it is reached by its path:
`${status.stack_free}`, `${frames.0.data}`; a path that is not there fails the step and names what is. Variables there always are: the inputs, `${stage}`, `${station}` when
given and `${unit}` once it is known.

## Built-in keywords

| Keyword | |
|---|---|
| `log  TEXT..` | A line in the log. |
| `run  COMMAND  [ARG..]` | A program through the shell, in the suite's folder. Its output is the value; an exit code other than 0 fails the step with the last line it wrote. |
| `check  VALUE  LIMIT` | VALUE judged against LIMIT. **The test goes on** when the check fails, so every value is measured. |
| `set  VALUE` | The value itself: `${n} =  set  20`. |
| `sleep  SECONDS` | |
| `unit  ID` | The unit under test: the chip's own id (an MCU's unique id, not a serial number written later). |
| `fail  TEXT` | Fails the test here. |
| `should-contain  TEXT  PART` | Fails when TEXT does not contain PART. |
| `record  NAME  VALUE..` | A fact about the run learned while it runs, such as the version an instrument reports: kept with the run beside the inputs (pages, history) and usable as `${NAME}`. |

Any other failure ends the test at that step; the following tests still run.

## Limits

| Limit | Passes when |
|---|---|
| `3.20 .. 3.40 V` | the value's leading number is within, ends included |
| `>= 80 %` | at least |
| `<= 2.5 mA` | at most |
| `== node-1.4.0` | the value is exactly this (numbers compare as numbers: `8` == `8.0`) |
| `!= bootloader` | anything else |

The unit after the numbers is for people: it is shown with the value and in the reason, not converted. A decimal
comma is read as a point. The reason is always given: `2.91 V below 3.2 V (limit 3.2 .. 3.4 V)`.

## Stages and options

`--stage` says when the run is made. The CI stages build on each other, in this order:

| Stage | When | A test tagged for it runs |
|---|---|---|
| `commit` (default; `ci` is the same) | after every push: quick checks that the build boots and talks | at commit, merge, nightly and release |
| `merge` | before a branch joins main | at merge, nightly and release |
| `nightly` | every night on the bench: the long and the slow ones | at nightly and release |
| `release` | before a version goes out: everything, hand-held tests too | at release |
| `production` | on the jig, every board made | at production only |
| `burn-in` | a long run, hours or days | at burn-in only |

A test with no stage tag runs in every stage. A skipped test says why: `not run in stage commit`,
`option temp not fitted`. Which stage a test belongs to is a judgement worth making with your AI: the skill
proposes a split, quick and essential first, slow and rare later.

## Libraries

A library is any program that reads one JSON line per call on its standard input and answers one JSON line on its
standard output. It is started once, at its first keyword, and its input is closed at the end of the run.

Call:

```json
{"keyword": "voltage", "args": ["TP3"], "stage": "production", "unit": "0x2C00…"}
```

Answer, all fields optional:

```json
{"value": "3.312", "log": ["TP3: 3.312 V"]}
{"error": "no supply on TP3"}
```

`value` becomes the keyword's value (text as is, anything else as JSON), `log` lines go into the log, and `error`
fails the step with that text. What the library writes to its standard error is shown in the terminal. A library
that ends without answering fails the step.

## Python libraries

`testcraft py MODULE[:CLASS] [ARG..]` serves a Python module, or an object of its class made with the ARGs, as a
library: `library  dut  testcraft py --python .venv/bin/python board:Board http://bench:8095`. Keywords are the
Python names exactly (`read_memory`); an argument that reads as JSON or as a 0x number is passed as that value,
`name=value` by name; what the keyword prints goes to the log, an exception fails the step with its type, text and
the file and line it came from. `describe` lists the keywords with their parameters.

## What a run leaves

In `--out DIR` (default `results/<app>-<time>` beside the suite):

- `report.html`: the verdict (the page is green or red), the run's details, statistics by tag, every measurement
  with its limit and reason, and each test.
- `log.html`: every step with its arguments, value, check, log lines and time; failed tests open.
- `junit.xml`: for CI servers.
- `output.json`: everything, for tools and assistants.

With a history (`testcraft init ORG`), one line per run goes to `~/TestCraft/<org>/runs/<yyyy-mm>.jsonl`: each test's
verdict and every check's value, with the unit's id, the stage, the station, the inputs and the suite's fingerprint.
