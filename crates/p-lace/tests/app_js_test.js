// Run by tests/app_js.rs: the logic of assets/app.js against stand-ins for the browser (no browser is available where
// the tests run). Exits non-zero at the first failed check.
'use strict';
const assert = require('assert');
const path = require('path');

const handlers = {};
const calls = [];
const errorBox = { textContent: '', hidden: true };
const secretBox = { hidden: true };
const secret = { textContent: '', closest: () => secretBox };
let typing = false;
global.document = {
  body: {},
  addEventListener: (name, fn) => { handlers[name] = fn; },
  querySelectorAll: () => [],
  querySelector: (sel) => {
    if (sel === '.error') { return errorBox; }
    if (sel === 'form.dirty') { return typing ? {} : null; }
    return null;
  },
  getElementById: (id) => (id === 'secret' ? secret : null),
};
global.window = {
  htmx: { defineExtension: (n, e) => { calls.push(['define', n, e]); }, trigger: (el, name) => { calls.push(['trigger', name]); } },
  location: { assign: (u) => { calls.push(['goto', u]); } },
};
const app = require(path.resolve(process.argv[2]));

function el(attrs, props) {
  const a = attrs || {};
  return Object.assign({
    type: 'text', value: '', checked: false,
    getAttribute: (n) => (n in a ? a[n] : null),
    hasAttribute: (n) => n in a,
    closest: () => null,
    classList: { add() {}, remove() {} },
  }, props || {});
}
function form(fields) {
  return Object.assign(el({}), { querySelectorAll: () => fields, closest: () => null });
}
function member(attrs, props) { const b = {}; app.member(el(attrs, props), b); return b; }

// typed members
assert.deepStrictEqual(member({ name: 'purpose' }, { value: 'latency' }), { purpose: 'latency' });
assert.deepStrictEqual(member({ name: 'purpose' }, { value: '' }), {}, 'an empty optional member is left out');
assert.deepStrictEqual(member({ name: 'until', 'data-type': 'time', 'data-null-empty': '' }, { value: '' }), { until: null }, 'null-empty: remove the end');
assert.deepStrictEqual(member({ name: 'until', 'data-type': 'time' }, { value: '2027-01-16T09:00' }), { until: '2027-01-16T09:00:00.000Z' }, 'a local time becomes an ISO time (TZ=UTC here)');
assert.deepStrictEqual(member({ name: 'share', 'data-type': 'list' }, { value: 'bob, carol  dave\nerin' }), { share: ['bob', 'carol', 'dave', 'erin'] });
assert.deepStrictEqual(member({ name: 'share', 'data-type': 'list' }, { value: ' , ' }), { share: [] });
assert.deepStrictEqual(member({ name: 'capacity', 'data-type': 'int' }, { value: '3' }), { capacity: 3 });
assert.deepStrictEqual(member({ name: 'x', 'data-type': 'bool' }, { type: 'checkbox', checked: true }), { x: true });
assert.deepStrictEqual(member({ name: 'x', 'data-type': 'bool' }, { type: 'checkbox', checked: false }), { x: false });
assert.deepStrictEqual(member({ name: 'x', 'data-type': 'json' }, { value: '{"a":[1]}' }), { x: { a: [1] } });
assert.throws(() => member({ name: 'x', 'data-type': 'json' }, { value: '{' }));
assert.deepStrictEqual(member({ name: 'scope', 'data-prefix': 'host:' }, { value: 'ws01' }), { scope: 'host:ws01' });
assert.deepStrictEqual(member({ name: 'scope', 'data-prefix': 'host:' }, { value: '' }), {});
assert.deepStrictEqual(member({}, { value: 'unnamed' }), {}, 'a field with no name is not sent');
assert.deepStrictEqual(member({ name: 'note' }, { value: '"quoted" <b>' }), { note: '"quoted" <b>' }, 'no escaping of values: JSON.stringify does it');

// what a form or a button stands for
const f = form([el({ name: 'purpose' }, { value: 'p' }), el({ name: 'until', 'data-type': 'time' }, { value: '2027-01-16T09:00' })]);
assert.deepStrictEqual(app.payload(f), { purpose: 'p', until: '2027-01-16T09:00:00.000Z' });
assert.deepStrictEqual(app.payload(el({ 'data-json': '{"until":null}' })), { until: null });
assert.deepStrictEqual(app.payload(el({})), {}, 'a button without data-json sends {}');
assert.deepStrictEqual(app.payload(el({ 'data-json': '{"unshare":["a\\"b"]}' })), { unshare: ['a"b'] });

// the extension: JSON, and the header, except for GET
assert.strictEqual(calls.filter((c) => c[0] === 'define' && c[1] === 'place-json').length, 1, 'registered with htmx');
for (const verb of ['post', 'put', 'patch', 'delete']) {
  const evt = { detail: { verb, headers: {} } };
  assert.strictEqual(app.extension.onEvent('htmx:configRequest', evt), true);
  assert.strictEqual(evt.detail.headers['Content-Type'], 'application/json', verb);
}
const g = { detail: { verb: 'get', headers: {} } };
app.extension.onEvent('htmx:configRequest', g);
assert.deepStrictEqual(g.detail.headers, {});
const other = { detail: { verb: 'post', headers: {} } };
app.extension.onEvent('htmx:beforeRequest', other);
assert.deepStrictEqual(other.detail.headers, {});
let mime = null;
const xhr = { overrideMimeType: (m) => { mime = m; } };
assert.strictEqual(app.extension.encodeParameters(xhr, { ignored: 1 }, f), '{"purpose":"p","until":"2027-01-16T09:00:00.000Z"}');
assert.strictEqual(mime, 'text/json');
assert.strictEqual(app.extension.encodeParameters(xhr, {}, el({})), '{}');
assert.strictEqual(app.extension.encodeParameters(xhr, {}, el({ 'data-json': 'not json' })), '{}');

// what happens with the answer
function answer(attrs, successful, status, text, extra) {
  const e = Object.assign(el(attrs), extra || {});
  calls.length = 0;
  errorBox.textContent = ''; errorBox.hidden = true; secret.textContent = ''; secretBox.hidden = true;
  handlers['htmx:afterRequest']({ detail: { elt: e, successful, xhr: { status, responseText: text } } });
  return e;
}
answer({ 'data-act': '' }, true, 200, '{"type":"reservation"}');
assert.deepStrictEqual(calls, [['trigger', 'place:changed']], 'success: the page refreshes');
assert.strictEqual(errorBox.hidden, true);
answer({ 'data-act': '' }, false, 409, '{"error":{"code":"held","message":"holder: already holds a place"}}');
assert.strictEqual(errorBox.textContent, 'held: holder: already holds a place');
assert.strictEqual(errorBox.hidden, false);
assert.deepStrictEqual(calls, [], 'failure: nothing refreshes');
answer({ 'data-act': '' }, false, 503, '<html>');
assert.strictEqual(errorBox.textContent, '503: the server refused the request');
answer({ 'data-act': '', 'data-after': 'secret' }, true, 201, '{"secret":"place_abc"}');
assert.strictEqual(secret.textContent, 'place_abc');
assert.strictEqual(secretBox.hidden, false);
assert.deepStrictEqual(calls, [], 'a token is shown, the page is not refreshed under it');
answer({ 'data-act': '', 'data-after': 'goto:/' }, true, 201, '{}');
assert.deepStrictEqual(calls, [['goto', '/']]);
answer({}, true, 200, '{}'); // not one of ours: ignored
assert.deepStrictEqual(calls, []);
// text is shown as text
answer({ 'data-act': '' }, false, 400, '{"error":{"code":"invalid","message":"<img src=x onerror=alert(1)>"}}');
assert.strictEqual(errorBox.textContent, 'invalid: <img src=x onerror=alert(1)>');

// a refresh of the content does not take the page from under someone who is typing
function before(id) { let stopped = false; handlers['htmx:beforeRequest']({ detail: { elt: { id } }, preventDefault: () => { stopped = true; } }); return stopped; }
typing = true;
assert.strictEqual(before('content'), true);
assert.strictEqual(before('other'), false, 'only the content refresh is held back');
typing = false;
assert.strictEqual(before('content'), false);

// the page's forms are marked dirty when typed in
let marked = false;
handlers['input']({ target: { closest: () => ({ classList: { add: () => { marked = true; } } }) } });
assert.strictEqual(marked, true);

// a request that could not be sent
errorBox.textContent = '';
handlers['htmx:sendError']({ detail: { elt: el({ 'data-act': '' }) } });
assert.strictEqual(errorBox.textContent, 'the server could not be reached');

console.log('app.js: all checks passed');
