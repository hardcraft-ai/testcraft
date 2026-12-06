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
| `option  NAME  [description]` | Something fitted on some units only (a sensor, a variant). Given at run time with `--option NAME`. |
| `input  NAME..` | Values the run must be given with `--set NAME=VALUE`: the firmware flashed, the serial to write. They become `${NAME}`. |
| `library  NAME  COMMAND` | A keyword library: the command that starts it, in the suite's folder. Its keywords are `NAME.keyword`. |
| `setup`, `teardown` | The steps under them run before the first test and after the last. A failed setup fails every test; teardown always runs. |
| `test  NAME  [tags..]  when OPTION` | A test. Tags in brackets; `ci`, `production` and `burn-in` are stages. `when OPTION` runs it only when the option is fitted. |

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

`--stage ci` (the default), `production` or `burn-in`. A test tagged with a stage runs only in it; a test without a
stage tag runs in every stage. A skipped test says why: `not run in stage ci`, `option temp not fitted`.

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
