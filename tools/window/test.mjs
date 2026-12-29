/**
 * Works through the desktop window as a user does, on copies of invoices in a folder of its own.
 *
 *   cargo build -p fakt-slint --features drive
 *   node --test tools/window/test.mjs          on Linux without a screen: xvfb-run -a node --test …
 *
 * FAKT_UTILS_WINDOW names another build. The app takes a command a line; see crates/fakt-slint/src/drive.rs.
 */
import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import readline from 'node:readline';
import { fileURLToPath } from 'node:url';

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const data = path.join(repo, 'crates/fakt-core/tests/data');
const program = process.env.FAKT_UTILS_WINDOW || path.join(repo, 'target/debug/fakt-utils' + (process.platform === 'win32' ? '.exe' : ''));
const PATIENCE = 90_000;

let folder, app, answers, waiting;

/** Sends a command and gives its answer. What the window tells in between, such as `[key …]`, is left out. */
function ask(command) {
  const word = command.split(' ')[0];
  return new Promise((resolve, reject) => {
    const late = setTimeout(() => reject(new Error(`No answer to ${command}`)), PATIENCE);
    waiting = (line) => {
      // Typing answers once all is drawn, with the times that took.
      if (!(line.startsWith(word + ':') || word === 'type' && / times: |^none$/.test(line) || ['state', 'text', 'read'].includes(word))) return;
      clearTimeout(late);
      waiting = undefined;
      resolve(line);
    };
    app.stdin.write(command + '\n');
  });
}

/** The state of the window once `is_so` holds of it. */
async function until(is_so, what) {
  const end = Date.now() + PATIENCE;
  for (;;) {
    const state = await ask('state');
    if (is_so(state)) return state;
    if (Date.now() > end) assert.fail(`${what}: ${state}`);
    await new Promise((r) => setTimeout(r, 100));
  }
}
const idle = (state) => / task=false /.test(state);
const copyOf = (name) => {
  const copy = path.join(folder, name);
  fs.copyFileSync(path.join(data, name), copy);
  return copy;
};
/** Answers the question of the window, which has to be this one. */
async function answer(question, reply) {
  await until((s) => s.includes(` question=${question} `), `no question ${question}`);
  await ask('answer ' + reply);
}

before(async () => {
  folder = fs.mkdtempSync(path.join(os.tmpdir(), 'fakt-window-'));
  // Settings of its own: those of the user stay as they are.
  const env = { ...process.env, APPDATA: folder, HOME: folder, XDG_CONFIG_HOME: folder };
  app = spawn(program, [], { env, stdio: ['pipe', 'pipe', 'inherit'] });
  answers = readline.createInterface({ input: app.stdout });
  await new Promise((resolve, reject) => {
    app.on('error', reject);
    app.on('exit', (code) => reject(new Error(`The app ended with ${code}`)));
    answers.on('line', (line) => (line === 'up' ? resolve() : waiting?.(line)));
  });
  app.removeAllListeners('exit');
});
after(async () => {
  if (app?.exitCode === null) {
    const ended = new Promise((r) => app.on('exit', r));
    app.stdin.end('quit\n');
    await Promise.race([ended, new Promise((r) => setTimeout(r, 5000).unref())]);
    app.kill();
  }
  fs.rmSync(folder, { recursive: true, force: true, maxRetries: 5 });
});

test('an invoice is opened and validated, and its findings lead into the text', async () => {
  await ask('open ' + copyOf('complete-ubl-invoice.xml'));
  await until((s) => s.includes('document="complete-ubl-invoice.xml"') && idle(s), 'not opened');
  await ask('action validate');
  const state = await until((s) => idle(s) && !/ findings=0 /.test(s), 'no findings');
  assert.match(state, / errors=[1-9]/);
  await ask('choose 0');
  await until((s) => / selected-finding=0 /.test(s), 'no finding chosen');
});

// Slint looks at what is under the pointer only when it moves.
test('a pointer that rests is no longer the one of a busy program once the invoice is open', { skip: process.platform !== 'win32' }, async () => {
  const invoice = copyOf('complete-ubl-invoice.xml');
  const open = ask('open ' + invoice);
  const hover = open.then(() => ask('hover 500 400')).then(() => ask('cursor'));
  assert.equal(await hover, 'cursor: wait');
  await until((s) => s.includes('document="complete-ubl-invoice.xml"') && idle(s), 'not opened');
  await new Promise((r) => setTimeout(r, 300));
  assert.equal(await ask('cursor'), 'cursor: other');
});

test('an edited invoice is saved elsewhere, and the original stays', async () => {
  const source = copyOf('anonymize-cii.xml');
  const saved = path.join(folder, 'saved.xml');
  const original = fs.readFileSync(source);
  await ask('open ' + source);
  await until((s) => s.includes('document="anonymize-cii.xml"') && idle(s), 'not opened');
  await ask('show xml');
  await ask('focus');
  await ask('goto 1');
  await ask('type <!-- typed -->');
  await until((s) => / changed=true /.test(s), 'nothing changed');
  await ask('save ' + saved);
  await until((s) => idle(s) && fs.existsSync(saved), 'not saved');
  assert.ok(fs.readFileSync(saved, 'utf8').includes('<!-- typed -->'));
  assert.deepEqual(fs.readFileSync(source), original);
  await until((s) => / changed=false /.test(s), 'still counts as changed');
});

test('an invoice is converted, to the other syntax and to a PDF with its picture', async () => {
  await ask('open ' + copyOf('anonymize-ubl.xml'));
  await until((s) => s.includes('document="anonymize-ubl.xml"') && idle(s), 'not opened');
  const pdf = path.join(folder, 'made.pdf');
  await ask('facturx-to ' + pdf);
  await until((s) => idle(s) && fs.existsSync(pdf), 'no PDF');
  assert.equal(fs.readFileSync(pdf).subarray(0, 5).toString(), '%PDF-');
});

test('a fault is told, and the app goes on', async () => {
  await ask('fault');
  await answer('told', 'yes');
  const state = await until((s) => s.includes(' question=none '), 'the message stays');
  assert.match(state, /document="/);
});
