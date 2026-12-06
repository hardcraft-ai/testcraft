// SPDX-License-Identifier: Apache-2.0
// TestCraft for VS Code: run a test from its line, see each measured value against its limit on the line that
// measured it, the report and the log in tabs of their own. Runs made anywhere (your AI in the terminal, CI on
// this disk, an imported Robot Framework run) are shown the same way as soon as their output.json is written.
const vscode = require('vscode');
const cp = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');

let out;
let diagCheck;
let diagRun;
let status;
let ctx;
const shown = new Map(); // suite file (fsPath) -> { run, dir }
const panels = {}; // 'report' | 'log' -> WebviewPanel
let lastDir = null;
const running = new Set();

function log() {
  if (!out) out = vscode.window.createOutputChannel('TestCraft');
  return out;
}

const deco = {
  pass: vscode.window.createTextEditorDecorationType({ after: { color: new vscode.ThemeColor('testing.iconPassed'), margin: '0 0 0 2em' } }),
  fail: vscode.window.createTextEditorDecorationType({
    after: { color: new vscode.ThemeColor('testing.iconFailed'), margin: '0 0 0 2em' },
    backgroundColor: new vscode.ThemeColor('diffEditor.removedLineBackground'),
    isWholeLine: true,
  }),
  skip: vscode.window.createTextEditorDecorationType({ after: { color: new vscode.ThemeColor('testing.iconSkipped'), margin: '0 0 0 2em' } }),
  value: vscode.window.createTextEditorDecorationType({ after: { color: new vscode.ThemeColor('descriptionForeground'), margin: '0 0 0 2em', fontStyle: 'italic' } }),
};

function activate(context) {
  ctx = context;
  diagCheck = vscode.languages.createDiagnosticCollection('testcraft');
  diagRun = vscode.languages.createDiagnosticCollection('testcraft run');
  status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 50);
  status.command = 'testcraft.report';
  context.subscriptions.push(diagCheck, diagRun, status, ...Object.values(deco));

  context.subscriptions.push(
    vscode.commands.registerCommand('testcraft.runSuite', (uri) => runFrom(uri, null)),
    vscode.commands.registerCommand('testcraft.runTest', (file, name) => runFrom(vscode.Uri.file(file), name)),
    vscode.commands.registerCommand('testcraft.rerun', () => ctx.workspaceState.get('last') && runWith(ctx.workspaceState.get('last'))),
    vscode.commands.registerCommand('testcraft.pickStage', pickStage),
    vscode.commands.registerCommand('testcraft.report', () => lastDir && openPage('report', path.join(lastDir, 'report.html'))),
    vscode.commands.registerCommand('testcraft.log', () => lastDir && openPage('log', path.join(lastDir, 'log.html'))),
    vscode.commands.registerCommand('testcraft.openRun', async (uri) => {
      if (!uri) {
        const pick = await vscode.window.showOpenDialog({ filters: { 'TestCraft run': ['json'] } });
        uri = pick && pick[0];
      }
      if (uri) loadRun(uri.fsPath, true);
    }),
    vscode.commands.registerCommand('testcraft.clear', () => {
      shown.clear();
      diagRun.clear();
      vscode.window.visibleTextEditors.forEach(paint);
    }),
    vscode.commands.registerCommand('testcraft.skills', () => skills(true)),
    vscode.commands.registerCommand('testcraft.view', (uri) => {
      uri = uri || vscode.window.activeTextEditor?.document.uri;
      if (uri) vscode.commands.executeCommand('vscode.openWith', uri, 'testcraft.suite');
    }),
    vscode.window.registerCustomEditorProvider('testcraft.suite', { resolveCustomTextEditor }, { webviewOptions: { retainContextWhenHidden: true } }),
    vscode.languages.registerCodeLensProvider({ language: 'testcraft' }, { provideCodeLenses: lenses }),
    vscode.workspace.onDidOpenTextDocument(check),
    vscode.workspace.onDidSaveTextDocument(check),
    vscode.workspace.onDidChangeTextDocument((e) => {
      // Values shown belong to the text that was run; once it changes they would point at wrong lines.
      if (shown.has(e.document.uri.fsPath) && e.contentChanges.length) {
        shown.delete(e.document.uri.fsPath);
        diagRun.delete(e.document.uri);
        vscode.window.visibleTextEditors.filter((ed) => ed.document === e.document).forEach(paint);
      }
    }),
    vscode.window.onDidChangeVisibleTextEditors((eds) => eds.forEach(paint)),
  );

  // A run written anywhere in the workspace, by anybody, is shown.
  const w = vscode.workspace.createFileSystemWatcher('**/output.json');
  let timer;
  const seen = (uri) => {
    clearTimeout(timer);
    timer = setTimeout(() => loadRun(uri.fsPath, false), 400);
  };
  w.onDidCreate(seen);
  w.onDidChange(seen);
  context.subscriptions.push(w);

  vscode.workspace.textDocuments.forEach(check);
  skills(false).catch((e) => log().appendLine(`skills: ${e}`));
}

function deactivate() {}

// ---------------------------------------------------------------- the program

function program() {
  const set = vscode.workspace.getConfiguration('testcraft').get('path');
  if (set) return set;
  const exe = process.platform === 'win32' ? 'testcraft.exe' : 'testcraft';
  const dirs = (process.env.PATH || '').split(path.delimiter).concat([path.join(os.homedir(), '.local', 'bin'), path.join(os.homedir(), '.cargo', 'bin')]);
  for (const d of dirs) {
    const p = path.join(d, exe);
    if (d && fs.existsSync(p)) return p;
  }
  throw new Error('testcraft was not found: install it (github.com/hardcraft-ai/testcraft) or set testcraft.path');
}

function exec(args, cwd) {
  return new Promise((resolve) => {
    let exe;
    try {
      exe = program();
    } catch (e) {
      return resolve({ code: 251, out: '', err: e.message });
    }
    cp.execFile(exe, args, { cwd, maxBuffer: 1 << 28 }, (err, stdout, stderr) => resolve({ code: err ? err.code ?? 1 : 0, out: stdout, err: stderr }));
  });
}

// ---------------------------------------------------------------- the suite: check and lenses

async function check(doc) {
  if (doc.languageId !== 'testcraft' || doc.uri.scheme !== 'file') return;
  const r = await exec(['check', '--json', doc.uri.fsPath], path.dirname(doc.uri.fsPath));
  let problems = [];
  try {
    problems = JSON.parse(r.out || '[]');
  } catch {
    if (r.err) log().appendLine(r.err);
  }
  diagCheck.set(
    doc.uri,
    problems.map((p) => {
      const line = Math.max(0, Math.min((p.line || 1) - 1, doc.lineCount - 1));
      const d = new vscode.Diagnostic(doc.lineAt(line).range, p.message, vscode.DiagnosticSeverity.Error);
      d.source = 'testcraft check';
      return d;
    }),
  );
}

function stage() {
  return ctx.workspaceState.get('stage') || vscode.workspace.getConfiguration('testcraft').get('stage') || 'commit';
}

async function setStage(s) {
  await ctx.workspaceState.update('stage', s);
  for (const [file, set] of views) set.forEach((p) => p.webview.postMessage({ type: 'state', state: stateOf(file) }));
}

async function pickStage() {
  const s = await vscode.window.showQuickPick(['commit', 'merge', 'nightly', 'release', 'production', 'burn-in'], { placeHolder: `Stage for runs started here (now ${stage()})` });
  if (s) await setStage(s);
}

function lenses(doc) {
  const out = [];
  let top = null;
  for (let i = 0; i < doc.lineCount; i++) {
    const t = doc.lineAt(i).text;
    if (!top && /^(suite|tests)\b/.test(t)) top = i;
    const m = /^test(?:\s{2,}|\t)(.*?)(?=\s{2,}|\t|$)/.exec(t);
    if (m) {
      const r = new vscode.Range(i, 0, i, 0);
      out.push(new vscode.CodeLens(r, { title: '$(play) Run', command: 'testcraft.runTest', arguments: [doc.uri.fsPath, m[1]] }));
    }
  }
  const r = new vscode.Range(top ?? 0, 0, top ?? 0, 0);
  out.unshift(
    new vscode.CodeLens(r, { title: '$(run-all) Run the suite', command: 'testcraft.runSuite', arguments: [doc.uri] }),
    new vscode.CodeLens(r, { title: `stage: ${stage()}`, command: 'testcraft.pickStage' }),
  );
  const s = shown.get(doc.uri.fsPath);
  if (s) {
    const c = s.run.counts || {};
    out.push(new vscode.CodeLens(r, { title: `${s.run.status === 'PASS' ? '✔' : '✘'} ${c.pass}/${(c.pass || 0) + (c.fail || 0)} · report`, command: 'testcraft.report' }));
    out.push(new vscode.CodeLens(r, { title: 'log', command: 'testcraft.log' }));
  }
  return out;
}

// ---------------------------------------------------------------- running

async function runFrom(uri, test) {
  uri = uri || vscode.window.activeTextEditor?.document.uri;
  if (!uri) return;
  const doc = await vscode.workspace.openTextDocument(uri);
  if (doc.isDirty) await doc.save();
  const text = doc.getText();
  const file = uri.fsPath;
  const st = stage();
  // Inputs the suite asks for, remembered per suite; options fitted, asked when the stage is not ci.
  const sets = [];
  for (const m of text.matchAll(/^input(?:\s{2,}|\t)(.+)$/gm)) {
    for (const name of m[1].split(/\s{2,}|\t/).flatMap((c) => c.split(/\s+/)).filter(Boolean)) {
      if (name.startsWith('#')) break;
      const key = `input:${file}:${name}`;
      let v = ctx.workspaceState.get(key);
      if (v === undefined) {
        v = await vscode.window.showInputBox({ prompt: `TestCraft: ${name} for this suite (kept for the next runs)`, value: '' });
        if (v === undefined) return;
        await ctx.workspaceState.update(key, v);
      }
      sets.push(`${name}=${v}`);
    }
  }
  const opts = [...text.matchAll(/^option(?:\s{2,}|\t)(\S+)(?:(?:\s{2,}|\t)(.+))?$/gm)].map((m) => ({ id: m[1], label: m[1], description: m[2] || '' }));
  let options = ctx.workspaceState.get(`options:${file}`);
  if (opts.length && !['ci', 'commit'].includes(st) && options === undefined) {
    const pick = await vscode.window.showQuickPick(opts.map((o) => ({ ...o, picked: false })), { canPickMany: true, placeHolder: 'What is fitted on this unit?' });
    if (!pick) return;
    options = pick.map((p) => p.id);
    await ctx.workspaceState.update(`options:${file}`, options);
  }
  const job = { file, test, stage: st, sets, options: options || [] };
  await ctx.workspaceState.update('last', job);
  return runWith(job);
}

const procs = new Map(); // suite file -> its running process

function post(file, m) {
  (views.get(file) || new Set()).forEach((p) => p.webview.postMessage(m));
}

async function runWith(job) {
  if (running.has(job.file)) return vscode.window.showInformationMessage('TestCraft: this suite is running already.');
  const args = ['run', job.file, '--json', '--events', '--stage', job.stage];
  if (job.test) args.push('--test', job.test);
  job.sets.forEach((s) => args.push('--set', s));
  job.options.forEach((o) => args.push('--option', o));
  if (!vscode.workspace.getConfiguration('testcraft').get('history')) args.push('--no-history');
  let exe;
  try {
    exe = program();
  } catch (e) {
    return vscode.window.showErrorMessage(e.message);
  }
  running.add(job.file);
  log().appendLine(`$ testcraft ${args.map((a) => (/\s/.test(a) ? JSON.stringify(a) : a)).join(' ')}`);
  const title = job.test ? `TestCraft: ${job.test}` : `TestCraft: ${path.basename(job.file)}`;
  await vscode.window.withProgress({ location: vscode.ProgressLocation.Notification, title, cancellable: true }, (progress, cancel) =>
    new Promise((resolve) => {
      const p = cp.spawn(exe, args, { cwd: path.dirname(job.file) });
      procs.set(job.file, p);
      post(job.file, { type: 'start', test: job.test });
      cancel.onCancellationRequested(() => p.kill());
      let stdout = '';
      let rest = '';
      p.stdout.on('data', (d) => (stdout += d));
      p.stderr.on('data', (d) => {
        const lines = (rest + String(d)).split('\n');
        rest = lines.pop();
        for (const line of lines.filter(Boolean)) {
          let ev = null;
          if (line.startsWith('{"event"')) {
            try {
              ev = JSON.parse(line);
            } catch {}
          }
          if (!ev) {
            log().appendLine(line);
            continue;
          }
          post(job.file, { type: 'event', ev });
          if (ev.event === 'test') {
            log().appendLine(`${ev.status}  ${ev.test}${ev.message ? '  ' + ev.message : ''}`);
            progress.report({ message: `${ev.status === 'PASS' ? '✔' : ev.status === 'FAIL' ? '✘' : '○'} ${ev.test}` });
          }
        }
      });
      p.on('close', (code) => {
        running.delete(job.file);
        procs.delete(job.file);
        post(job.file, { type: 'stopped' });
        try {
          const r = JSON.parse(stdout);
          loadRun(r.output, true);
        } catch {
          if (code !== 0) vscode.window.showErrorMessage(`TestCraft: the run did not finish (${code}); see the TestCraft output.`);
          log().show(true);
        }
        resolve();
      });
    }),
  );
}

// ---------------------------------------------------------------- showing a run

const loaded = new Map(); // output.json -> mtime shown

function loadRun(file, force) {
  let st;
  let run;
  try {
    st = fs.statSync(file);
    run = JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch {
    return;
  }
  if (!run || !run.testcraft || !Array.isArray(run.tests)) return;
  if (!force && loaded.get(file) === st.mtimeMs) return;
  loaded.set(file, st.mtimeMs);
  const dir = path.dirname(file);
  lastDir = dir;
  const source = run.source && path.resolve(dir, run.source);
  if (source) {
    shown.set(source, { run, dir });
    post(source, { type: 'run', run });
    post(source, { type: 'history', runs: historyOf(source, run.tests_app) });
  }
  diagnostics(run, source);
  vscode.window.visibleTextEditors.forEach(paint);
  statusOf(run);
  const when = vscode.workspace.getConfiguration('testcraft').get('openReport');
  if (when === 'always' || (when === 'onFailure' && run.status === 'FAIL')) openPage('report', path.join(dir, 'report.html'));
  else if (panels.report) openPage('report', path.join(dir, 'report.html'), true);
  if (panels.log) openPage('log', path.join(dir, 'log.html'), true);
}

function steps(list, out = []) {
  for (const s of list || []) {
    out.push(s);
    steps(s.steps, out);
  }
  return out;
}

function unitOf(c) {
  return c.unit && !/[a-z%°]/i.test(c.value) ? ` ${c.unit}` : '';
}

function stepText(s) {
  if (s.check) return `${s.check.ok ? '✔' : '✘'} ${s.check.value}${unitOf(s.check)}   ${s.check.ok ? s.check.limit : s.message}`;
  if (s.status === 'FAIL') return `✘ ${s.message}`;
  if (s.value != null && s.value !== '') return `→ ${s.value.length > 90 ? s.value.slice(0, 87) + '…' : s.value}`;
  return null;
}

function paint(ed) {
  const s = shown.get(ed.document.uri.fsPath);
  const sets = { pass: [], fail: [], skip: [], value: [] };
  if (s) {
    const last = ed.document.lineCount - 1;
    const at = (line, kind, text, hover) => {
      if (!line || line - 1 > last || !text) return;
      const r = ed.document.lineAt(line - 1).range;
      sets[kind].push({ range: new vscode.Range(r.end, r.end), renderOptions: { after: { contentText: text } }, hoverMessage: hover });
    };
    const run = s.run;
    for (const t of run.tests) {
      const word = { PASS: '✔ PASS', FAIL: '✘ FAIL', SKIP: '○ SKIP' }[t.status];
      at(t.line, t.status === 'PASS' ? 'pass' : t.status === 'FAIL' ? 'fail' : 'skip', `${word}  ${dur(t.ms)}${t.message ? '   ' + t.message : ''}`, t.message);
    }
    for (const st of steps(run.setup).concat(steps(run.teardown), run.tests.flatMap((t) => steps(t.steps)))) {
      const text = stepText(st);
      const kind = st.check ? (st.check.ok ? 'pass' : 'fail') : st.status === 'FAIL' ? 'fail' : 'value';
      const hover = new vscode.MarkdownString(
        [`**${st.keyword}** ${st.args.map((a) => '`' + a + '`').join(' ')}`, st.message, (st.log || []).map((l) => '    ' + l).join('\n'), `${dur(st.ms)}`].filter(Boolean).join('\n\n'),
      );
      at(st.line, kind, text, hover);
    }
  }
  for (const k of Object.keys(deco)) ed.setDecorations(deco[k], sets[k]);
}

function diagnostics(run, source) {
  if (!source || !fs.existsSync(source)) return;
  const uri = vscode.Uri.file(source);
  const list = [];
  const all = steps(run.setup).concat(steps(run.teardown), run.tests.flatMap((t) => steps(t.steps)));
  for (const s of all) {
    if (s.status !== 'FAIL' || !s.line || (s.steps || []).some((c) => c.status === 'FAIL')) continue;
    const d = new vscode.Diagnostic(new vscode.Range(s.line - 1, 0, s.line - 1, 999), s.check ? `${s.check.value}${unitOf(s.check)}: ${s.message}` : s.message, vscode.DiagnosticSeverity.Error);
    d.source = 'testcraft run';
    list.push(d);
  }
  for (const t of run.tests) {
    if (t.status === 'FAIL' && t.line && !list.length) {
      const d = new vscode.Diagnostic(new vscode.Range(t.line - 1, 0, t.line - 1, 999), `${t.name}: ${t.message}`, vscode.DiagnosticSeverity.Error);
      d.source = 'testcraft run';
      list.push(d);
    }
  }
  diagRun.set(uri, list);
}

function dur(ms) {
  if (ms == null) return '';
  if (ms < 1000) return `${ms} ms`;
  const s = ms / 1000;
  return s < 60 ? `${s.toFixed(s < 10 ? 2 : 1)} s` : `${Math.floor(s / 60)} min ${Math.round(s % 60)} s`;
}

// The status bar: the last verdict, and how many runs of this application in a row were green.
function statusOf(run) {
  const key = `streak:${run.tests_app}`;
  const before = ctx.globalState.get(key) || 0;
  const streak = run.status === 'PASS' ? before + 1 : 0;
  ctx.globalState.update(key, streak);
  const c = run.counts || {};
  status.text = `$(beaker) ${run.status === 'PASS' ? '✔' : '✘'} ${c.pass}/${(c.pass || 0) + (c.fail || 0)}${streak > 1 ? ` · ${streak} green in a row` : ''}`;
  status.tooltip = `${run.suite}: ${run.status}${run.unit ? `, unit ${run.unit}` : ''} (${run.stage}). Click for the report.`;
  status.backgroundColor = run.status === 'PASS' ? undefined : new vscode.ThemeColor('statusBarItem.errorBackground');
  status.show();
  if (run.status === 'PASS' && before === 0 && ctx.globalState.get(`seen:${run.tests_app}`)) {
    vscode.window.setStatusBarMessage(`$(pass-filled) ${run.suite}: back to green`, 6000);
  } else if ([10, 25, 50, 100, 250, 500, 1000].includes(streak)) {
    vscode.window.showInformationMessage(`TestCraft: ${streak} green runs in a row for ${run.tests_app}.`);
  }
  ctx.globalState.update(`seen:${run.tests_app}`, true);
}

// ---------------------------------------------------------------- the view of a suite

const views = new Map(); // suite file -> Set of webview panels

function stateOf(file) {
  const inputs = {};
  for (const k of ctx.workspaceState.keys().filter((k) => k.startsWith(`input:${file}:`))) inputs[k.slice(`input:${file}:`.length)] = ctx.workspaceState.get(k);
  return { stage: stage(), inputs, options: ctx.workspaceState.get(`options:${file}`) || [] };
}

/// The runs of this suite kept beside it (results/<app>-*/output.json), oldest first.
function historyOf(file, app) {
  const dir = path.join(path.dirname(file), 'results');
  let names = [];
  try {
    names = fs.readdirSync(dir).filter((n) => !app || n.startsWith(app + '-'));
  } catch {
    return [];
  }
  const out = [];
  for (const n of names.sort().slice(-60)) {
    try {
      const r = JSON.parse(fs.readFileSync(path.join(dir, n, 'output.json'), 'utf8'));
      if (path.resolve(r.source || '') !== path.resolve(file)) continue;
      out.push({ status: r.status, start: r.start, counts: r.counts, unit: r.unit, dir: path.join(dir, n) });
    } catch {}
  }
  return out.sort((a, b) => String(a.start).localeCompare(String(b.start)));
}

function lastRunOf(file) {
  const s = shown.get(file);
  if (s) return s;
  const h = historyOf(file);
  const last = h[h.length - 1];
  if (!last) return null;
  try {
    const run = JSON.parse(fs.readFileSync(path.join(last.dir, 'output.json'), 'utf8'));
    return { run, dir: last.dir };
  } catch {
    return null;
  }
}

async function suiteOf(doc) {
  // The text as it is in the editor, saved or not: checked and read from a copy.
  const tmp = path.join(os.tmpdir(), `testcraft-${process.pid}-${path.basename(doc.uri.fsPath)}`);
  fs.writeFileSync(tmp, doc.getText());
  const [shown, checked] = await Promise.all([exec(['show', '--json', tmp], path.dirname(doc.uri.fsPath)), exec(['check', '--json', tmp], path.dirname(doc.uri.fsPath))]);
  let suite = null;
  let problems = [];
  try {
    suite = JSON.parse(shown.out);
  } catch {}
  try {
    problems = JSON.parse(checked.out || '[]');
  } catch {}
  if (!suite && !problems.length) problems = [{ line: 0, message: (shown.err || checked.err || 'testcraft did not answer').trim() }];
  return { suite, problems };
}

function viewHtml(panel) {
  const base = vscode.Uri.file(path.join(ctx.extensionPath, 'view'));
  const css = panel.webview.asWebviewUri(vscode.Uri.joinPath(base, 'view.css'));
  const js = panel.webview.asWebviewUri(vscode.Uri.joinPath(base, 'view.js'));
  const nonce = Math.random().toString(36).slice(2) + Math.random().toString(36).slice(2);
  return `<!DOCTYPE html><html><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src ${panel.webview.cspSource}; script-src 'nonce-${nonce}'; img-src ${panel.webview.cspSource} data:;">
<link rel="stylesheet" href="${css}"></head><body><div id="app"></div><script nonce="${nonce}" src="${js}"></script></body></html>`;
}

function askAI(prompt) {
  vscode.env.clipboard.writeText(prompt);
  vscode.commands.executeCommand('claude-vscode.focus').then(
    () => vscode.window.showInformationMessage('TestCraft: the question is on the clipboard: paste it to Claude (⌘V) and send.'),
    () => vscode.window.showInformationMessage('TestCraft: the question is on the clipboard: paste it to your AI chat.'),
  );
}

function resolveCustomTextEditor(doc, panel) {
  const file = doc.uri.fsPath;
  panel.webview.options = { enableScripts: true, localResourceRoots: [vscode.Uri.file(path.join(ctx.extensionPath, 'view'))] };
  panel.webview.html = viewHtml(panel);
  if (!views.has(file)) views.set(file, new Set());
  views.get(file).add(panel);
  let timer;
  const refresh = async () => {
    const { suite, problems } = await suiteOf(doc);
    panel.webview.postMessage({ type: 'suite', suite, problems, state: stateOf(file) });
    const last = lastRunOf(file);
    if (last && suite && last.run.suite_hash === suite.hash) panel.webview.postMessage({ type: 'run', run: last.run });
    panel.webview.postMessage({ type: 'history', runs: historyOf(file, suite && suite.tests_app) });
  };
  const sub = vscode.workspace.onDidChangeTextDocument((e) => {
    if (e.document === doc) {
      clearTimeout(timer);
      timer = setTimeout(refresh, 500);
    }
  });
  panel.onDidDispose(() => {
    sub.dispose();
    views.get(file)?.delete(panel);
  });
  panel.webview.onDidReceiveMessage(async (m) => {
    switch (m.type) {
      case 'ready':
        return refresh();
      case 'run': {
        if (doc.isDirty) await doc.save();
        const st = stateOf(file);
        const job = { file, test: m.test || null, stage: st.stage, sets: Object.entries(st.inputs).map(([k, v]) => `${k}=${v}`), options: st.options };
        const { suite } = await suiteOf(doc);
        const missing = (suite?.inputs || []).filter((i) => !(i in st.inputs) || st.inputs[i] === '');
        for (const i of missing) {
          const v = await vscode.window.showInputBox({ prompt: `TestCraft: ${i} for this suite (kept for the next runs)` });
          if (v === undefined) return;
          await ctx.workspaceState.update(`input:${file}:${i}`, v);
          job.sets.push(`${i}=${v}`);
        }
        panel.webview.postMessage({ type: 'state', state: stateOf(file) });
        await ctx.workspaceState.update('last', job);
        return runWith(job);
      }
      case 'stop':
        return procs.get(file)?.kill();
      case 'stage':
        return setStage(m.stage);
      case 'input':
        await ctx.workspaceState.update(`input:${file}:${m.name}`, m.value);
        return;
      case 'option': {
        const cur = new Set(ctx.workspaceState.get(`options:${file}`) || []);
        m.on ? cur.add(m.id) : cur.delete(m.id);
        await ctx.workspaceState.update(`options:${file}`, [...cur]);
        return panel.webview.postMessage({ type: 'state', state: stateOf(file) });
      }
      case 'text':
        return vscode.commands.executeCommand('vscode.openWith', doc.uri, 'default');
      case 'line': {
        const line = Math.max(0, (m.line || 1) - 1);
        return vscode.window.showTextDocument(doc, { viewColumn: vscode.ViewColumn.Beside, selection: new vscode.Range(line, 0, line, 0), preview: true });
      }
      case 'report':
      case 'log': {
        const last = lastRunOf(file);
        if (last) openPage(m.type, path.join(last.dir, `${m.type}.html`));
        return;
      }
      case 'ask': {
        const last = lastRunOf(file);
        if (m.kind === 'why') {
          return askAI(`The TestCraft test "${m.test}" in ${file} failed${last ? ` (run: ${path.join(last.dir, 'output.json')})` : ''}. Read the run and the suite, tell me in plain words why it failed and what on the board or in the firmware it points to, and what to check next. Use the testcraft skill.`);
        }
        if (m.kind === 'describe') {
          return askAI(`Write the comments for the test "${m.test}" in the TestCraft suite ${file}, for someone new to testing: above the test, why it is there and what a failure would tell about the board; above or beside each step, what it does; beside every check, where its limit comes from (a datasheet section, a requirement, a measurement). Plain words, no jargon. Change only comments. Use the testcraft skill.`);
        }
        return askAI(`Suggest tests for the TestCraft suite ${file}. Design them as an outsider, not as the one who wrote the firmware: give the work to a fresh agent that reads only what the board must do (the suite's requirements lines, datasheets, the spec) and the keywords the libraries offer (testcraft keywords), never the firmware's source, so the tests check the requirements and not what the code happens to do. Mark the suite with "designed-by" and "requirements". If the suite has a "poc" line it is a proof of concept: then write quick tests from the code yourself, no outsider needed. Then propose the tests that are missing with a limit for every measurement and where each limit comes from, and put each in the stage it belongs to: after a commit (quick, every push), before a merge, nightly (long and slow ones), release (everything, hand-held tests too), production (every board on the jig) or burn-in (hours). Explain the split in plain words, then ask me before you write them into the suite. Use the testcraft skill.`);
      }
    }
  });
}

// ---------------------------------------------------------------- the report and the log in tabs

function openPage(kind, file, quiet) {
  if (!fs.existsSync(file)) return;
  lastDir = path.dirname(file);
  let html = fs.readFileSync(file, 'utf8');
  // Links between the report and the log open in the other tab.
  html = html.replace(
    '</body>',
    `<script>(function(){const vs=acquireVsCodeApi();document.addEventListener('click',e=>{const a=e.target.closest('a');if(!a)return;const h=a.getAttribute('href')||'';const m=/^(report|log)\\.html(#.*)?$/.exec(h);if(m){e.preventDefault();vs.postMessage({open:m[1],hash:m[2]||''});}});})();</script></body>`,
  );
  let p = panels[kind];
  if (!p) {
    if (quiet) return;
    p = vscode.window.createWebviewPanel(`testcraft.${kind}`, kind === 'log' ? 'TestCraft log' : 'TestCraft report', { viewColumn: vscode.ViewColumn.Beside, preserveFocus: true }, { enableScripts: true, retainContextWhenHidden: true });
    p.onDidDispose(() => delete panels[kind]);
    p.webview.onDidReceiveMessage((m) => m.open && openPage(m.open, path.join(lastDir, `${m.open}.html`)));
    panels[kind] = p;
  } else if (!quiet) {
    p.reveal(undefined, true);
  }
  p.webview.html = html;
}

// ---------------------------------------------------------------- skills for Claude

async function skills(asked) {
  const src = [path.join(ctx.extensionPath, 'media', 'skills'), path.join(ctx.extensionPath, '..', 'skill')].find((d) => fs.existsSync(d));
  if (!src) return asked && vscode.window.showErrorMessage('TestCraft: no skills packed with the extension.');
  const names = fs.readdirSync(src).filter((n) => fs.existsSync(path.join(src, n, 'SKILL.md')));
  const home = path.join(os.homedir(), '.claude', 'skills');
  const missing = names.filter((n) => !fs.existsSync(path.join(home, n)));
  if (!asked) {
    if (!missing.length || ctx.globalState.get('skillsOffered')) return;
    await ctx.globalState.update('skillsOffered', true);
    const go = await vscode.window.showInformationMessage(`TestCraft: let Claude use TestCraft's skills (${missing.join(', ')}): writing suites, libraries for your bench, reading failures? They go to ~/.claude/skills.`, 'Install', 'Not now');
    if (go !== 'Install') return;
  }
  fs.mkdirSync(home, { recursive: true });
  for (const n of names) {
    const dest = path.join(home, n);
    if (fs.existsSync(dest) && !fs.existsSync(path.join(dest, '.testcraft'))) continue; // not ours: left as it is
    fs.cpSync(path.join(src, n), dest, { recursive: true });
    fs.writeFileSync(path.join(dest, '.testcraft'), 'installed by the TestCraft extension\n');
  }
  vscode.window.showInformationMessage(`TestCraft: skills ${names.join(', ')} in ~/.claude/skills. A new Claude session sees them.`);
}

module.exports = { activate, deactivate };
