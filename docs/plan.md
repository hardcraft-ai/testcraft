# Plan

TestCraft is the test runner of the Hardcraft family: PCBCraft makes the board and its test points, the jig holds it
on probes, TestCraft runs the test, SourceCraft knows its parts. The same suite tests the board in CI while it is
developed and on the jig when it is built.

## Rules behind it

- **One suite, two places.** CI and production run the same text; stages choose tests, never a second copy.
- **The test belongs to the firmware.** The suite is kept with the application it tests and changes with it. A
  unit's result counts only for the application it was tested with.
- **The reason travels to the end.** Value, limit, unit and why, from the library to the page, junit.xml and the
  history. Never a bare pass or fail.
- **Everything measured is kept.** A failed check does not stop the test; the history is never pruned.
- **The unit is known by its chip.** The MCU's own unique id, so a board that failed once is known when it comes
  back.
- **Any language for keywords.** Libraries are programs behind a line protocol, so jig firmware tools, instrument
  drivers and scripts serve alike.
- **Designed by an outsider.** The one who wrote the firmware, person or AI, does not design its tests: a fresh
  agent that sees only the requirements, datasheets and the jig's keywords does. The suite says who designed it
  and from what (`designed-by`, `requirements`), and the pages and history keep it. Except a proof of concept
  (`poc`): developed and tested fast from the code, marked as such, never counted as a unit's pass. When a
  customer chooses no requirements and no outsider, that is their call: the suite says so, and the source of the
  tests is always on record. From POC to production: `revision`, `check --strict`, and production and release runs refuse a suite
that is a POC or lacks a designer, requirements, descriptions or limit sources.
- **Written for the next reader.** Comments are part of the suite: what it tests, why each test is there, where
  each limit comes from; shown in the view, the pages and to the AI.
- **Your data, your database.** Plain files by default; where the history goes after that is the user's choice.

## AI first, and fun

Make testing fun again: a test runs from its line, the value appears beside the check that measured it, the reason
is there at once, and nobody fights the syntax. The person talks with their AI; the AI writes suites and
libraries, runs them with the same `testcraft` command, and reads the failures; the editor shows every run, whoever
started it, with the report and the log in tabs of their own.

- **The engine judges and keeps the record; judgement is skills.** Writing a suite from what a board must do, a
  library for a bench, porting a Robot Framework suite, reading why a unit failed: skills for the user's AI, with
  small commands under them. A feature goes into the engine only when it is counting or keeping.
- **The command line is read by an AI first.** Every command has `--help`, every result `--json`, every error says
  where (file and line) and what is there instead.
- **A fresh assistant is the test.** Before a release, an assistant with only the skills and `testcraft help` writes
  and runs a suite for a made-up board, with a strong and a small model; where it gets stuck decides the next work.
- **Gaps go back to the tool.** When the tool falls short in real work (the first pilot is a board's endurance and
  hardware tests), the gap is written down and fixed in the tool, not worked around by hand.

## Lessons from keyword-driven testing

Where writing suites for an existing keyword-driven framework turned into a fight, and the answer here:

- **One kind of variable.** No separate signs for scalars, lists and dictionaries: `${name}` only. A value is text or
  JSON, and a part of it is reached by its path, `${reply.vdd}`, `${frames.0}`.
- **A keyword is called by the name its library gives.** No rewriting between `Read Voltage`, `read_voltage` and
  `readVoltage`, no matching that ignores case or spaces. The library lists its keywords and their arguments, so
  `testcraft check` finds a misspelt keyword before anything is run.
- **A clear line between the suite and the library.** The suite says what is tested, in what order, and the limits:
  data a person reviews. Anything that computes (loops, conditions, parsing, list and dictionary handling) belongs in
  a library, in a real programming language. If a step needs an `if` or a `for`, it is a keyword.
- **No collection operations in the suite.** Lists and dictionaries are built and taken apart in the library; the
  suite only reads a field with its path.
- **Errors say where.** A wrong suite is told by line and cell before the run; a failed step names the value, the
  limit and the library's own words.

## Moving from Robot Framework, and staying with it

Three ways, chosen per suite and per library, not once for a whole organisation:

1. **Port.** `testcraft port SUITE.robot` turns what converts mechanically (settings, test cases, keyword calls,
   variables, tags, setup and teardown) into a TestCraft suite and lists, by line, what needs judgement: logic in the
   suite moved into a library, list and dictionary handling, checks that were assertions without a limit. The
   judgement is the work of the user's assistant with the TestCraft skill; the command does the mechanical part and
   says what is left. Python keyword libraries may be ported to any language, Rust included, or kept (2).
2. **Run alongside.** A library that cannot or may not be ported (an instrument vendor's Python package, a company
   rule) stays as it is: the Python bridge serves it to TestCraft over the line protocol, and `.robot` suites run
   as they are (TC-12).
3. **Stay with Robot Framework, keep the record.** Where the policy is to run Robot Framework, TestCraft still adds
   what it is for: `testcraft import output.xml --unit ID` takes a Robot run into the unit's history and the
   TestCraft pages, and a small Robot library gives Robot suites TestCraft's `check` with limits and reasons and the
   unit's identity.

## Done (0.0.3)

Comments as part of the suite: suite, test and step descriptions (limit sources) in the view, report, log,
`show --json` and output.json; RF `<doc>` imported. `designed-by` and `requirements`; `check` hints at what is
missing. `poc` for a proof of concept: tests from the code, no hints about the designer, runs marked and never a
unit's pass. The view's "Ask AI for tests" hands the design to a fresh agent without the firmware source; "Ask AI to
describe it" writes a test's comments.

Also in 0.0.3: `record NAME VALUE` (facts learned during the run, such as an instrument's version, kept with
it); `repeat N` (a test written once, run as NAME 1 .. N); release binaries for Linux (x86_64, aarch64, static)
and macOS on a version tag, so CI hosts and jigs take a pinned version without Rust.

## Done (0.0.2)

`testcraft import output.xml`: Robot Framework runs into the history and the TestCraft pages, nested keywords,
loops and branches kept as nested steps; `--unit-var` takes the unit's id from a logged variable.

## Done (0.0.1)

Suites with settings, setup, tests, teardown, tags and options; variables and inputs; built-in keywords; libraries
over JSON lines; checks with range, at-least, at-most, equal and not-equal limits; stages; report.html, log.html,
junit.xml, output.json; history per organisation with the verdict per unit and application.

## Next

1. **Library timeouts** and a library's own setup (`library jig  CMD  timeout 10`); a hung jig must fail the step,
   not the run.
2. **Retries for flaky links** (`check .. retry 3`), kept visible: the report shows every attempt.
3. **Burn-in**: a test that repeats for a time (`repeat 2 h every 30 s`) with the values as a series in the log and
   min / max / spread checks.
4. **User keywords** written in the suite itself, and resource files shared between suites.
5. **Output compatible with existing tools**: Robot Framework's output.xml, so its report tools and CI plugins
   read TestCraft runs, written from the public description in our own code.
6. **Series and trends**: a measurement over many units (spread, drift by date or station) from the history, in the
   report.
7. **Libraries for the family**: BusCraft instruments (VISA-style), the jig tester's capabilities, programmers
   (flash and read back), label printing after a pass.
8. **Parallel stations**: several jigs on one machine, each with its own library processes.
9. **The web view**: a run live as it goes (steps, values against their limits), the history by unit, product and
   station, failures with their reasons, trends of a measurement, the resources and who holds them, the suites. The
   same pages served by `testcraft serve` on a jig's machine or as files from CI.
10. **CI integrations**: a ready step for GitHub Actions and Forgejo Actions, GitLab and Jenkins through junit.xml; a
   summary of the run in the job page and the pull request, failures annotated at the suite's line, the report pages
   as the job's artefact, and a hardware test that waits in a queue for a free bench instead of failing.
11. **Test resources**: see below.

## Test resources

A hardware test needs things: a probe, a power supply, a meter, a jig, a unit on a bench. Two runs must not take the
same one, and the record must say which one measured.

- The suite says what it needs by what it can do, not by name: `needs  probe  swd`, `needs  supply  0..5 V 1 A`,
  `needs  jig  sensor-node-b`. A CI run does not name a bench.
- Before the run the resources are reserved and handed to the libraries (`${probe}`, `${supply}`); a reservation is
  held by a heartbeat, so a crashed run does not keep a bench, and released at the end.
- The resources found are the run's: which probe, which meter (and its calibration date) measured each unit goes to
  the result and the history.
- The unit's identity can come from the resource: a probe or a bootloader reads the chip's id before the test.
- Where the resources are kept is a backend: a plain file of the bench's resources to start, and a protocol so a
  lab's own system can serve them. The reference is the lab system TestCraft grew out of, which already finds the
  probes and boards on every USB port, reads their chips' ids, reserves them with handles and a watchdog, and
  answers "which free bench can do this".
