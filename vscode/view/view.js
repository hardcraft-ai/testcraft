// SPDX-License-Identifier: Apache-2.0
// The TestCraft view of a suite: what it tests in plain words, a button to run it, cards that light up as the run
// goes on, each measurement as a gauge between its limits, the runs before, and the words of testing explained.
(function () {
  'use strict';
  const vs = acquireVsCodeApi();
  const app = document.getElementById('app');
  let S = null; // the suite (testcraft show --json)
  let problems = [];
  let state = { stage: 'commit', inputs: {}, options: [] };
  let run = null; // the last run's output.json
  let history = []; // earlier runs: { status, start, counts, unit, dir }
  let live = null; // { tests: {name: {status, steps: []}}, done, total } while a run goes on

  const STAGES = [
    { id: 'commit', name: 'After a commit', say: 'Every push. Quick checks that the build boots and talks: minutes, not more.', ci: true },
    { id: 'merge', name: 'Before a merge', say: 'Before a branch joins main: the hardware tests of everything it touches.', ci: true },
    { id: 'nightly', name: 'Nightly', say: 'Every night on the bench: the long and the slow ones, cold boots, all of it.', ci: true },
    { id: 'release', name: 'Release', say: 'Before a version goes out: everything, the hand-held tests too.', ci: true },
    { id: 'production', name: 'Production', say: 'On the jig, every board made, before it gets its label.' },
    { id: 'burn-in', name: 'Burn-in', say: 'A long run, hours or a weekend, for what only time shows.' },
  ];
  const STAGE_IDS = STAGES.map((s) => s.id).concat('ci');
  const ORDER = ['commit', 'merge', 'nightly', 'release'];
  const rank = (s) => ORDER.indexOf(s === 'ci' ? 'commit' : s);

  const WORDS = [
    ['Test', 'A question to the board with an answer that can be checked: does the supply stay between 3.2 and 3.4 V?'],
    ['Limit', 'The range a value must be in to pass. Written once, with where it came from: a datasheet, or good boards measured.'],
    ['Smoke test', 'The first quick look after a change: does it power up, boot and answer. If there is smoke, stop here.'],
    ['Independent test design', 'The tests are designed by someone who did not write the firmware, from what the board must do. The author tests what the code does; an outsider tests what it should do, and catches the mistakes the author cannot see.'],
    ['Proof of concept (POC)', 'Trying an idea fast: the developer (or the AI) writes quick tests straight from the code. Good for speed; not proof that the board does what it must.'],
    ['Unit test', 'A test of one small piece of code on its own, usually on the computer, without the board.'],
    ['Hardware-in-the-loop (HIL)', 'The real board on a bench, driven and measured by the tests, as part of CI.'],
    ['CI (continuous integration)', 'Tests that run by themselves when code changes: after a commit, before a merge, every night.'],
    ['Regression', 'Something that worked before and broke. Running the same tests every time is how it is caught early.'],
    ['Verification', 'Showing the board does what its specification says, test by test, with the evidence kept.'],
    ['Validation', 'Showing it does what the user needs in real use. Verification asks "built right?", validation "right thing?".'],
    ['Production test', 'Every board made is tested on the jig before it ships; the result is kept under the board\'s own id.'],
    ['Burn-in / endurance', 'Running for hours or days to find faults that only time brings: leaks, drift, rare resets.'],
    ['Unit id', 'The chip\'s own unique number. Every run of a board is kept under it, so its history follows it.'],
    ['Flaky test', 'A test that sometimes fails without a real fault. Find out why: a flaky test teaches people to ignore red.'],
    ['Keyword', 'One step of a test, like jig.voltage TP3. Keywords come from libraries in any language.'],
  ];

  function el(tag, attrs, ...kids) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs || {})) {
      if (k === 'class') e.className = v;
      else if (k === 'text') e.textContent = v;
      else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
      else if (v !== undefined && v !== null && v !== false) e.setAttribute(k, v);
    }
    for (const k of kids.flat()) if (k != null && k !== false) e.append(k instanceof Node ? k : document.createTextNode(String(k)));
    return e;
  }
  const send = (m) => vs.postMessage(m);
  const fmt = (n) => (Number.isInteger(n) ? String(n) : String(Math.round(n * 1e6) / 1e6));
  function dur(ms) {
    if (ms == null) return '';
    if (ms < 1000) return `${ms} ms`;
    const s = ms / 1000;
    return s < 60 ? `${s.toFixed(s < 10 ? 1 : 0)} s` : `${Math.floor(s / 60)} min ${Math.round(s % 60)} s`;
  }
  function ago(iso) {
    const t = Date.parse(iso);
    if (isNaN(t)) return iso;
    const m = Math.round((Date.now() - t) / 60000);
    if (m < 1) return 'just now';
    if (m < 60) return `${m} min ago`;
    if (m < 60 * 24) return `${Math.round(m / 60)} h ago`;
    return new Date(t).toLocaleString();
  }

  // What a check asks, in words.
  function says(l) {
    const u = l.unit ? ` ${l.unit}` : '';
    if (l.min != null && l.max != null) return `between ${fmt(l.min)} and ${fmt(l.max)}${u}`;
    if (l.min != null) return `at least ${fmt(l.min)}${u}`;
    if (l.max != null) return `at most ${fmt(l.max)}${u}`;
    const t = l.text || '';
    if (t.startsWith('== ')) return `must be ${t.slice(3)}`;
    if (t.startsWith('!= ')) return `must not be ${t.slice(3)}`;
    return t;
  }

  function stageTags(t) {
    return t.tags.filter((x) => STAGE_IDS.includes(x));
  }
  function runsIn(t, stage) {
    const st = stageTags(t);
    if (!st.length) return true;
    return st.some((x) => (rank(x) >= 0 && rank(stage) >= 0 ? rank(x) <= rank(stage) : x === stage));
  }
  function stageName(id) {
    const s = STAGES.find((x) => x.id === (id === 'ci' ? 'commit' : id));
    return s ? s.name : id;
  }

  // The result of a test: live while running, else from the last run of this suite text.
  function resultOf(name) {
    if (live && live.tests[name]) return live.tests[name];
    if (live) return null;
    if (!run) return null;
    const t = run.tests.find((x) => x.name === name);
    if (!t) return null;
    return { status: t.status, message: t.message, ms: t.ms, steps: flat(t.steps) };
  }
  function flat(list, out = []) {
    for (const s of list || []) {
      out.push(s);
      flat(s.steps, out);
    }
    return out;
  }

  function gauge(l, value) {
    const v = parseFloat(String(value).replace(',', '.'));
    if (l.min == null && l.max == null) return null;
    const lo = l.min != null ? l.min : Math.min(v, l.max) - Math.abs(l.max) * 0.5;
    const hi = l.max != null ? l.max : Math.max(v, l.min) + Math.abs(l.min) * 0.5 + 1;
    const span = hi - lo || 1;
    const a = lo - span * 0.25;
    const b = hi + span * 0.25;
    const pos = (x) => Math.max(0, Math.min(100, ((x - a) / (b - a)) * 100));
    const g = el('div', { class: 'gauge' });
    g.append(el('div', { class: 'ok', style: `left:${l.min != null ? pos(l.min) : 0}%;right:${l.max != null ? 100 - pos(l.max) : 0}%` }));
    if (!isNaN(v)) g.append(el('div', { class: 'pin', style: `left:${pos(v)}%` }));
    return g;
  }

  function measurement(step, res) {
    const l = step.limit;
    const done = res && res.steps ? res.steps.find((s) => s.line === step.line && s.check) : null;
    const name = l.name || step.args[0];
    const box = el('div', { class: 'm' + (done ? (done.check.ok ? ' ok' : ' bad') : '') });
    const val = done ? `${done.check.value}${done.check.unit && !/[a-z%°]/i.test(done.check.value) ? ' ' + done.check.unit : ''}` : '–';
    const ask = done && /\$\{/.test(l.text || '') ? says({ text: done.check.limit }) : says(l);
    box.append(el('div', { class: 'row' }, el('span', { class: 'what', text: `${name} ${ask}` }), el('span', { class: 'val', text: done ? `${done.check.ok ? '✔' : '✘'} ${val}` : val })));
    if (done) {
      const g = gauge(l, done.check.value);
      if (g) box.append(g);
      if (!done.check.ok) box.append(el('div', { class: 'why', text: done.message }));
    }
    if (step.note) box.append(el('div', { class: 'note', text: step.note }));
    return box;
  }

  function card(t, isSetup) {
    const res = isSetup ? setupResult(t) : resultOf(t.name);
    const skippedHere = !isSetup && !runsIn(t, state.stage);
    const notFitted = !isSetup && t.when && !state.options.includes(t.when);
    let cls = res ? res.status : '';
    if (live && live.current === t.name && (!res || res.status === 'RUN')) cls = 'RUN';
    const c = el('div', { class: `card ${cls}${isSetup ? ' SETUP' : ''}`, id: `t-${t.line}` });
    const head = el(
      'div',
      { class: 'head' },
      el('span', { class: 'light' }),
      el('span', { class: 'name', text: t.name, title: 'Show in the text', onclick: () => send({ type: 'line', line: t.line }) }),
      res && res.ms != null ? el('span', { class: 'meta', text: dur(res.ms) }) : null,
      !isSetup ? el('button', { class: 'primary', text: '▶ Run', disabled: !!live || null, title: `Run only "${t.name}"`, onclick: () => send({ type: 'run', test: t.name }) }) : null,
    );
    c.append(head);
    if (!isSetup) {
      const chips = el('div', { class: 'chips' });
      const st = stageTags(t);
      const short = { ci: 'commit', commit: 'commit', merge: 'merge', nightly: 'nightly', release: 'release' };
      if (st.length) st.forEach((x) => chips.append(el('span', { class: 'chip stage', text: rank(x) >= 0 ? `from ${short[x]}` : stageName(x), title: rank(x) >= 0 ? `Runs at ${stageName(x).toLowerCase()} and every later CI stage` : '' })));
      else chips.append(el('span', { class: 'chip', text: 'every stage' }));
      t.tags.filter((x) => !STAGE_IDS.includes(x)).forEach((x) => chips.append(el('span', { class: 'chip', text: x })));
      if (t.when) chips.append(el('span', { class: 'chip', text: `needs: ${(S.options.find((o) => o.id === t.when) || {}).name || t.when}` }));
      c.append(chips);
      if (t.doc) c.append(el('div', { class: 'doc', text: t.doc }));
      else c.append(el('div', { class: 'nodoc' }, el('span', { text: 'No description yet: why is this test here?' }),
        el('button', { text: '✨ Ask AI to describe it', onclick: () => send({ type: 'ask', kind: 'describe', test: t.name }) })));
    }
    // A failed measurement says why beside its gauge; the card says it only for other failures.
    const checkFailed = res && res.steps && res.steps.some((x) => x.check && !x.check.ok);
    if (res && res.message && !checkFailed) c.append(el('div', { class: 'why', text: res.message }));
    else if (!res && skippedHere) c.append(el('div', { class: 'why', text: `Not run at ${stageName(state.stage).toLowerCase()}: marked for ${stageTags(t).map(stageName).join(', ').toLowerCase()}.` }));
    else if (!res && notFitted) c.append(el('div', { class: 'why', text: `Runs when "${(S.options.find((o) => o.id === t.when) || {}).name || t.when}" is ticked.` }));
    const checks = t.steps.filter((s) => s.limit);
    if (checks.length) c.append(el('div', { class: 'meas' }, checks.map((s) => measurement(s, res))));
    // Every step, with its value once it has run.
    const det = el('details', { class: 'steps' }, el('summary', { text: `${t.steps.length} step${t.steps.length === 1 ? '' : 's'}` }));
    for (const s of t.steps) {
      const done = res && res.steps ? res.steps.find((x) => x.line === s.line) : null;
      const mark = done ? (done.status === 'PASS' ? '✔' : done.status === 'FAIL' ? '✘' : '○') : '·';
      const txt = `${s.assign ? '${' + s.assign + '} = ' : ''}${s.keyword} ${s.args.join('  ')}`;
      if (s.note) det.append(el('div', { class: 'snote', text: s.note }));
      det.append(
        el('div', { class: `s ${done ? done.status : ''}`, onclick: () => send({ type: 'line', line: s.line }) }, el('span', { text: mark }), el('span', { text: txt }),
          done && (done.value != null || done.message) ? el('span', { class: 'v', text: done.message && done.status === 'FAIL' ? done.message : `→ ${done.value}` }) : null),
      );
    }
    c.append(det);
    if (res && res.status === 'FAIL') c.append(el('div', { class: 'act' }, el('button', { text: '✨ Ask AI why', onclick: () => send({ type: 'ask', kind: 'why', test: t.name }) })));
    return c;
  }

  function setupResult() {
    const steps = live ? live.setup : run ? flat(run.setup) : null;
    if (!steps || !steps.length) return null;
    return { status: steps.some((s) => s.status === 'FAIL') ? 'FAIL' : live && live.current === 'setup' ? 'RUN' : 'PASS', steps, message: (steps.find((s) => s.status === 'FAIL') || {}).message };
  }

  function render() {
    app.textContent = '';
    if (!S) {
      app.append(el('div', { class: 'empty', text: problems.length ? '' : 'Reading the suite…' }));
      if (problems.length) app.append(problemBox());
      return;
    }
    const main = el('main');
    main.append(
      el(
        'header',
        { class: 'top' },
        el('div', { class: 'title' }, el('h1', { text: S.suite }), el('div', { class: 'sub', text: `Tests ${S.tests_app}${S.board ? ' on ' + S.board : ''}${S.revision ? ' · revision ' + S.revision : ''} · ${S.tests.length} tests` })),
        el('button', { class: 'primary big', text: live ? 'Running…' : '▶ Run the tests', disabled: !!live || problems.length > 0 || null, onclick: () => send({ type: 'run' }) }),
        el(
          'div',
          { class: 'tools' },
          live ? el('button', { text: '■ Stop', onclick: () => send({ type: 'stop' }) }) : null,
          el('button', { text: '✨ Ask AI for tests', title: 'Your AI suggests tests for this board and the stage each belongs to', onclick: () => send({ type: 'ask', kind: 'suggest' }) }),
          el('button', { text: 'Report', disabled: !run || null, onclick: () => send({ type: 'report' }) }),
          el('button', { text: 'Log', disabled: !run || null, onclick: () => send({ type: 'log' }) }),
          el('button', { text: 'Edit as text', onclick: () => send({ type: 'text' }) }),
        ),
      ),
    );
    if (problems.length) main.append(problemBox());
    if (S.doc) main.append(el('div', { class: 'doc suite', text: S.doc }));
    main.append(
      S.poc != null
        ? el('div', { class: 'designed poc', title: 'Quick tests written from the code while developing. They help you move fast; they do not prove the board meets its requirements.' },
            el('b', { text: 'Proof of concept' }), ` · tests written from the code${S.poc ? ': ' + S.poc : ''}. Production runs refuse it: when it becomes a product, make revision 1 with tests designed by an outsider.`)
        : S.designed_by
        ? el('div', { class: 'designed' }, el('b', { text: 'Designed by ' }), S.designed_by, S.requirements.length ? el('span', { text: ` · from ${S.requirements.join('; ')}` }) : null)
        : el('div', { class: 'designed missing', title: 'Tests are worth most when someone other than the firmware’s author designs them from the requirements' },
            'Who designed these tests is not recorded. Best: an outsider, from the requirements, not from the code.'),
    );

    // When and with what
    const stages = el('div', { class: 'stages' });
    for (const s of STAGES) {
      const on = state.stage === s.id || (state.stage === 'ci' && s.id === 'commit');
      const n = S.tests.filter((t) => runsIn(t, s.id)).length;
      stages.append(el('button', { class: 'stage' + (on ? ' on' : ''), title: s.say, onclick: () => send({ type: 'stage', stage: s.id }) }, el('b', { text: `${s.name} · ${n}` }), el('span', { text: s.say })));
    }
    const fields = el('div', { class: 'fields' });
    for (const i of S.inputs) {
      const inp = el('input', { type: 'text', value: state.inputs[i] || '', placeholder: i === 'firmware' ? 'e.g. the version flashed' : '' });
      inp.addEventListener('change', () => send({ type: 'input', name: i, value: inp.value }));
      fields.append(el('label', {}, el('span', { class: 'q', text: i }), inp));
    }
    if (S.options.length) {
      fields.append(el('span', { class: 'q', text: 'Fitted on this unit:' }));
      for (const o of S.options) {
        const cb = el('input', { type: 'checkbox' });
        cb.checked = state.options.includes(o.id);
        cb.addEventListener('change', () => send({ type: 'option', id: o.id, on: cb.checked }));
        fields.append(el('label', {}, cb, o.name));
      }
    }
    main.append(el('section', { class: 'setup' }, stages, fields.childNodes.length ? fields : null));

    // The verdict
    main.append(verdict());

    const cards = el('div', { class: 'cards' });
    if (S.setup.length) cards.append(card({ name: 'Before the tests (setup)', line: S.setup[0].line, tags: [], steps: S.setup }, true));
    for (const t of S.tests) cards.append(card(t));
    main.append(cards);

    main.append(
      el(
        'details',
        { class: 'learn' },
        el('summary', { text: 'Testing words in plain language' }),
        el('div', { class: 'words' }, WORDS.map(([w, d]) => el('div', {}, el('b', { text: w }), el('span', { text: d })))),
      ),
    );
    app.append(main);
  }

  function problemBox() {
    return el('div', { class: 'problems' }, el('b', { text: 'The suite has mistakes; fix them in the text (or ask your AI):' }), problems.map((p) => el('div', {}, el('a', { text: `line ${p.line}`, onclick: () => send({ type: 'line', line: p.line }) }), ` ${p.message}`)));
  }

  function verdict() {
    const v = el('div', { class: 'verdict' });
    const dots = el('div', { class: 'dots', title: 'The runs before, oldest first' });
    history.slice(-30).forEach((h, i, a) => dots.append(el('i', { class: `${h.status}${i === a.length - 1 ? ' last' : ''}`, title: `${h.status} ${ago(h.start)}${h.unit ? ' · unit ' + h.unit : ''}` })));
    if (live) {
      v.className = 'verdict RUN';
      const pct = live.total ? Math.round((100 * live.done) / live.total) : 0;
      v.append(el('div', { class: 'grow' }, el('div', { class: 'big', text: `Running ${live.current === 'setup' ? 'the setup' : live.current === 'teardown' ? 'the teardown' : '“' + live.current + '”'}…` }), el('div', { class: 'meta', text: `${live.done} of ${live.total} tests done · ${stageName(state.stage)}` }), el('div', { class: 'bar' }, el('i', { style: `width:${pct}%` }))));
    } else if (run) {
      const c = run.counts || {};
      const ran = (c.pass || 0) + (c.fail || 0);
      v.className = `verdict ${run.status}`;
      const text = run.status === 'PASS' ? (ran === 1 ? 'The test passed' : `All ${ran} tests passed`) : `${c.fail} of ${ran} failed`;
      v.append(
        el('div', { class: 'big', text: run.status === 'PASS' ? `✔ ${text}` : `✘ ${text}` }),
        el('div', { class: 'grow meta', text: `${ago(run.start)} · ${dur(run.ms)} · ${stageName(run.stage)}${c.skip ? ` · ${c.skip} not run here` : ''}${run.unit ? ' · unit ' + run.unit : ''}${run.message ? ' · ' + run.message : ''}` }),
        dots,
      );
    } else {
      v.append(el('div', { class: 'grow meta', text: 'Not run yet. Pick when it is run, then ▶ Run the tests. Your AI can run it too, and its runs show here.' }), dots);
    }
    return v;
  }

  window.addEventListener('message', (e) => {
    const m = e.data;
    if (m.type === 'suite') {
      S = m.suite;
      problems = m.problems || [];
      state = m.state || state;
    } else if (m.type === 'state') {
      state = m.state;
    } else if (m.type === 'run') {
      run = m.run;
      live = null;
    } else if (m.type === 'history') {
      history = m.runs || [];
    } else if (m.type === 'start') {
      const total = S ? S.tests.filter((t) => (!m.test || t.name.toLowerCase().includes(m.test.toLowerCase())) && runsIn(t, state.stage) && (!t.when || state.options.includes(t.when))).length : 0;
      live = { tests: {}, setup: [], current: 'setup', done: 0, total };
    } else if (m.type === 'event' && live) {
      const ev = m.ev;
      if (ev.event === 'start') {
        live.current = ev.test;
        live.tests[ev.test] = { status: 'RUN', steps: [] };
      } else if (ev.event === 'step') {
        if (ev.in === 'setup' || ev.in === 'teardown') live.setup.push(ev);
        else if (live.tests[ev.in]) live.tests[ev.in].steps.push(ev);
      } else if (ev.event === 'test') {
        const t = live.tests[ev.test] || (live.tests[ev.test] = { steps: [] });
        Object.assign(t, { status: ev.status, message: ev.message, ms: ev.ms });
        if (ev.status !== 'SKIP') live.done++;
        live.current = 'teardown';
      }
    } else if (m.type === 'stopped') {
      live = null;
    } else if (m.type === 'reveal') {
      const c = document.getElementById(`t-${m.line}`);
      if (c) c.scrollIntoView({ behavior: 'smooth', block: 'center' });
      return;
    }
    render();
  });
  render();
  send({ type: 'ready' });
})();
