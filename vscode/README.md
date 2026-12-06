# TestCraft for VS Code

Tests of real boards beside your code and your AI. Make testing fun again.

- **Run from the line.** Above a suite: *Run the suite* and the stage it runs in; above each test: *Run*. The
  inputs a suite asks for (the firmware flashed) are asked once and kept; the options fitted on the unit are asked
  when the stage is not `ci`.
- **Every value on the line that measured it.** When a run ends, each `check` shows its value and verdict at the end
  of its line (`✔ 3.31 V  3.2 .. 3.4 V`, `✘ 2.91 V  below 3.2 V`), each keyword its value, each test its verdict and
  time. Hover for the arguments, the reason and the log lines. Failures go to the **Problems** panel, where an AI
  in VS Code reads them too.
- **Runs made anywhere are shown.** A run your AI starts in the terminal (`testcraft run`), one written by CI to
  this disk, or a Robot Framework run taken in with `testcraft import`: as soon as its `output.json` is written,
  its values appear on the suite's lines and its report in its tab. You and your AI work on the same runs.
- **The report and the log in tabs of their own**, beside the code, kept up to date with the last run; links between
  them open the other tab.
- **The suite is checked as you write it**: `testcraft check` on open and save, mistakes by line in Problems.
- The status bar keeps the last verdict, and how many runs in a row have been green.
- **TestCraft: Install the skills for Claude** puts TestCraft's skills in `~/.claude/skills`.

Runs started here are tries and stay out of the history unless `testcraft.history` is on; the stage is
`testcraft.stage` or the one picked from the lens. It needs the `testcraft` program on the PATH, in
`~/.local/bin` or set in `testcraft.path`.
