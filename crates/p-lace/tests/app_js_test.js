// Run by tests/app_js.rs: the logic of assets/app.js against stand-ins for the browser and for htmx. They are no
// browser: an element here has only what the script reads and writes, and the order in which htmx tells of a refresh is
// written down below as read in assets/vendor/htmx.min.js, not produced by it. Exits non-zero at the first failed check.
'use strict';
const assert = require('assert');
const path = require('path');

class Elt {
  constructor(tag, attrs, props) {
    this.tag = tag;
    this.attrs = attrs || {};
    this.kids = [];
    this.parent = null;
    this.hidden = 'hidden' in this.attrs;
    this.textContent = '';
    this.heard = {};
    Object.assign(this, props);
  }
  get id() { return this.attrs.id; }
  get isConnected() { return this === body || (!!this.parent && this.parent.isConnected); }
  // As a browser: adding the same listener twice keeps one.
  addEventListener(name, fn) { (this.heard[name] = this.heard[name] || new Set()).add(fn); }
  getAttribute(n) { return n in this.attrs ? this.attrs[n] : null; }
  hasAttribute(n) { return n in this.attrs; }
  setAttribute(n, v) { this.attrs[n] = v; }
  removeAttribute(n) { delete this.attrs[n]; }
  add(...kids) { kids.forEach((k) => { k.parent = this; this.kids.push(k); }); return this; }
  matches(sel) {
    if (sel[0] === '#') { return this.attrs.id === sel.slice(1); }
    if (sel[0] === '.') { return this.attrs.class === sel.slice(1); }
    if (sel[0] === '[') { return sel.slice(1, -1) in this.attrs; }
    return this.tag === sel;
  }
  querySelectorAll(sel) { return this.kids.flatMap((k) => (k.matches(sel) ? [k] : []).concat(k.querySelectorAll(sel))); }
  querySelector(sel) { return this.querySelectorAll(sel)[0] || null; }
  closest(sel) { for (let e = this; e; e = e.parent) { if (e.matches(sel)) { return e; } } return null; }
  focus(how) { document.activeElement = this; this.focused = how; }
  setSelectionRange(start, end, direction) { Object.assign(this, { selectionStart: start, selectionEnd: end, selectionDirection: direction }); }
}

const handlers = {};
const capturing = {};
const calls = [];
const body = new Elt('body');
global.document = {
  body,
  activeElement: body,
  addEventListener: (name, fn, capture) => { assert.ok(!(name in handlers), name); handlers[name] = fn; capturing[name] = capture === true; },
  querySelectorAll: (sel) => body.querySelectorAll(sel),
  querySelector: (sel) => body.querySelector(sel),
  getElementById: (id) => body.querySelector('#' + id),
};

// An event at `e`: its own listeners hear it, and the document only while `e` is in it.
function tell(e, name, detail) {
  (e.heard[name] || []).forEach((fn) => fn({ detail }));
  if (e.isConnected && handlers[name]) { handlers[name]({ detail }); }
}
// htmx at a refresh of `#content`, as far as the script meets it. An event asks for the refresh; the script listens
// capturing, so it hears the event before htmx acts on it. htmx then tells `htmx:beforeRequest` on the content, or,
// while a refresh is under way, queues the request on that content and loses it with it. At the answer it tells
// `htmx:beforeSwap` on the old content, puts the new one in its place, tells `htmx:afterSwap` on the new one and
// `htmx:afterRequest` on a parent, with the request of the content that is gone.
let under = null;
let fetched = 0;
function put(content) {
  const around = body.kids.filter((k) => k.id !== 'content');
  body.kids.filter((k) => k.id === 'content').forEach((k) => { k.parent = null; });
  body.kids = [];
  body.add(...around, content);
  document.activeElement = body;
  return content;
}
function ask(name) {
  handlers[name]();
  if (under) { return; }
  under = document.getElementById('content');
  fetched += 1;
  tell(under, 'htmx:beforeRequest', { elt: under, requestConfig: { elt: under } });
}
function arrive(fresh) {
  const old = under;
  assert.ok(old, 'a refresh is under way');
  under = null;
  const requestConfig = { elt: old };
  const swap = { target: old, requestConfig, shouldSwap: true, serverResponse: '<main><div id="content"></div></main>' };
  tell(old, 'htmx:beforeSwap', swap);
  assert.strictEqual(swap.shouldSwap, true, 'a page is put in place');
  put(fresh);
  tell(fresh, 'htmx:afterSwap', { elt: fresh, requestConfig });
  tell(body, 'htmx:afterRequest', { elt: body, requestConfig, successful: true, xhr: { status: 200, responseText: '' } });
  return fresh;
}
// A refresh that brings no new content: refused with `status`, not sent at all (0), or answered with `text`, which is not
// the page. Returns whether htmx would still swap.
function fail(status, text) {
  const old = under;
  assert.ok(old, 'a refresh is under way');
  under = null;
  const requestConfig = { elt: old };
  const xhr = { status, responseText: text || '' };
  const detail = { elt: old, requestConfig, xhr };
  const swap = { target: old, requestConfig, xhr, shouldSwap: status === 200, serverResponse: text || '' };
  if (status) { tell(old, 'htmx:beforeSwap', swap); }
  if (status >= 400) { tell(old, 'htmx:responseError', detail); }
  tell(old, 'htmx:afterRequest', Object.assign({ successful: status ? status < 400 : undefined }, detail));
  if (!status) { tell(old, 'htmx:sendError', detail); }
  return swap.shouldSwap;
}
// An action: htmx tells of its request, and returns here what tells of its answer. The swap is `none`, its target is the
// `#content` the element was in (`hx-target` is inherited), and htmx tells of that swap, then of the answer at the
// element. An element a refresh has replaced by then is in no document: only its own listeners hear of it (read in
// htmx.min.js: a parent is told only where the element leaves while its own answer is handled).
function send(elt) {
  const requestConfig = { elt };
  const target = elt.closest('#content') || elt;
  tell(elt, 'htmx:beforeRequest', { elt, requestConfig });
  return (successful, status, text) => {
    const xhr = { status, responseText: text || '' };
    if (status) { tell(target, 'htmx:beforeSwap', { target, requestConfig, shouldSwap: successful, serverResponse: xhr.responseText }); }
    if (successful) { tell(target, 'htmx:afterSwap', { elt: target, requestConfig }); }
    tell(elt, 'htmx:afterRequest', { elt, requestConfig, successful: status ? successful : undefined, xhr });
    if (!status) { tell(elt, 'htmx:sendError', { elt, requestConfig, xhr }); }
  };
}
function answer(elt, successful, status, text) { send(elt)(successful, status, text); }

global.window = {
  htmx: {
    config: { defaultSettleDelay: 20 },
    defineExtension: (n, e) => { calls.push(['define', n, e]); },
    trigger: (el, name) => { calls.push(['trigger', name]); ask(name); },
  },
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
  }, props || {});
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
const f = Object.assign(el({}), { querySelectorAll: () => [el({ name: 'purpose' }, { value: 'p' }), el({ name: 'until', 'data-type': 'time' }, { value: '2027-01-16T09:00' })] });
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

// --- the pages, as the templates give their content (the parts the script touches) -----------------------------------

function field(name, served) {
  return new Elt('input', { name }, { type: 'text', value: served, defaultValue: served, selectionStart: null, selectionEnd: null, selectionDirection: null });
}
function form(attrs, ...fields) { return new Elt('form', Object.assign({ 'data-act': '' }, attrs)).add(...fields); }
function content(...kids) {
  return new Elt('div', { id: 'content' }).add(new Elt('div', { 'data-box': '' }).add(new Elt('p', { class: 'error', hidden: '' }), ...kids));
}
// templates/resource.html: the note, and the forms of the person's reservation or the one to reserve.
function resourcePage(note, held) {
  const api = '/api/v1/reservations/r1';
  const forms = held
    ? [form({ 'hx-patch': api }, field('until', '')), form({ 'hx-patch': api }, field('share', '')), form({ 'hx-patch': api }, field('hand_over', '')), new Elt('button', { 'hx-delete': api, 'data-act': '' })]
    : [form({ 'hx-post': '/api/v1/resources/ws01/reservations' }, field('purpose', ''), field('until', ''))];
  return content(form({ 'hx-put': '/api/v1/resources/ws01/note' }, field('note', note)), ...forms);
}
// templates/admin.html: the box of the secret, and one token form per mark, all with the same request.
function adminPage(marks) {
  const forms = marks.map((mark) => form(Object.assign({ 'hx-post': '/api/v1/tokens', 'data-after': 'secret' }, mark ? { 'data-form': mark } : {}), field('expires', '')));
  return content(new Elt('div', { 'data-secret-box': '', hidden: '' }).add(new Elt('pre', { id: 'secret' })), ...forms);
}
// templates/index.html: the filters, a form htmx does not send.
function listPage() {
  const state = new Elt('select', { name: 'state' }, { value: '', options: [{ value: '', defaultSelected: true }, { value: 'free', defaultSelected: false }] });
  return content(new Elt('form', { method: 'get', action: '/' }).add(field('kind', ''), state));
}

// templates/base.html: the line of a refresh that failed, outside what refreshes.
let stale = null;
function page(c) {
  assert.strictEqual(under, null, 'the scenario before left no refresh open');
  calls.length = 0;
  fetched = 0;
  body.kids = [];
  put(c);
  stale = new Elt('p', { id: 'stale', hidden: '' });
  body.add(stale);
  return c;
}
function the(root, name) {
  const found = root.querySelectorAll('[name]').filter((e) => e.attrs.name === name);
  assert.strictEqual(found.length, 1, name);
  return found[0];
}
// The person types `text` into `e`; with `at`, the field has the focus and the cursor stands there.
function type(e, text, at) {
  e.value = text;
  if (at !== undefined) { document.activeElement = e; e.setSelectionRange(at, at, 'none'); }
}
const values = (root) => root.querySelectorAll('[name]').map((e) => e.value);
const line = () => document.querySelector('.error');
const secret = () => [document.querySelector('#secret').textContent, document.querySelector('[data-secret-box]').hidden];

// --- the focus of a button or a link: it returns on an exact match only (tests/app_js.rs also runs this part alone) ---

function button(attrs, label) { return new Elt('button', attrs, { textContent: label }); }
function link(href) { return new Elt('a', href === null ? {} : { href }); }
// templates/resource.html, one reservation: who it is shared with, `No end`, two forms of the same request, `Release`;
// with `retired` the administrator's button below it.
function heldPage(sharees, retired) {
  const api = '/api/v1/reservations/r1';
  const stop = sharees.map((who) => button({ type: 'button', 'hx-patch': api, 'data-json': JSON.stringify({ unshare: [who] }) }, 'stop ' + who));
  return content(...stop,
    button({ type: 'button', 'hx-patch': api, 'data-json': '{"until":null}' }, 'no end'),
    form({ 'hx-patch': api }, field('until', ''), button({ type: 'submit' }, 'set end')),
    form({ 'hx-patch': api }, field('share', ''), button({ type: 'submit' }, 'share')),
    button({ type: 'button', 'hx-delete': api }, 'release'),
    retired ? button({ type: 'button', 'hx-patch': '/api/v1/resources/ws01', 'data-json': '{"retired":false}' }, 'bring back')
      : button({ type: 'button', 'hx-delete': '/api/v1/resources/ws01' }, 'retire'));
}
// Focus on the element `pick` takes from `before`; a change; returns the label or `href` of what has the focus in
// `after`, or null where it went nowhere.
function carried(before, pick, after) {
  const c = page(before);
  pick(c).focus();
  ask('sse:change');
  arrive(after);
  const at = document.activeElement;
  if (at === body) { return null; }
  assert.ok(at.isConnected, 'the focus is in the new content');
  assert.deepStrictEqual(at.focused, { preventScroll: true });
  return at.tag === 'a' ? at.getAttribute('href') : at.textContent;
}
const labelled = (label) => (c) => c.querySelectorAll('button').filter((b) => b.textContent === label)[0];
const nth = (tag, n) => (c) => c.querySelectorAll(tag)[n];

function theFocusReturnsOnAnExactMatchOnly() {
  // a button of its own request: told apart by `data-json`, and by method and address
  assert.strictEqual(carried(heldPage(['bob', 'carol']), labelled('stop carol'), heldPage(['carol', 'dave'])), 'stop carol');
  assert.strictEqual(carried(heldPage(['bob', 'carol']), labelled('stop bob'), heldPage(['carol'])), null, 'never to the button of another sharee');
  assert.strictEqual(carried(heldPage([]), labelled('release'), heldPage(['bob'])), 'release');
  assert.strictEqual(carried(heldPage([]), labelled('retire'), heldPage([], true)), null, 'the same address by another method');
  // a submit button is its form's request and `data-form`
  const tokens = (marks) => content(...marks.map((m) => form({ 'hx-post': '/api/v1/tokens', 'data-form': m }, button({ type: 'submit' }, m))));
  assert.strictEqual(carried(tokens(['person', 'read']), labelled('read'), tokens(['person', 'read'])), 'read');
  assert.strictEqual(carried(tokens(['person', 'read']), labelled('read'), tokens(['person'])), null);
  // two matches are none
  assert.strictEqual(carried(heldPage([]), labelled('share'), heldPage([])), null, 'two forms that nothing tells apart');
  assert.strictEqual(carried(heldPage(['bob']), labelled('stop bob'), heldPage(['bob', 'bob'])), null);
  // a link is its `href`
  const links = (...hrefs) => content(...hrefs.map(link));
  assert.strictEqual(carried(links('/r/a', '/r/b'), nth('a', 1), links('/r/b', '/r/c')), '/r/b');
  assert.strictEqual(carried(links('/r/a'), nth('a', 0), links('/r/b')), null);
  assert.strictEqual(carried(links('/r/a'), nth('a', 0), links('/r/a', '/r/a')), null, 'a name and a details link');
  // the link of a result that is shown once has its address only when the result is back in the new content
  const result = () => content(new Elt('div', { 'data-secret-box': '', hidden: '' }).add(new Elt('pre', { id: 'secret' }), new Elt('a', { 'data-open': '', hidden: '' })));
  const shown = result();
  const a = shown.querySelector('a');
  shown.querySelector('[data-secret-box]').hidden = false;
  shown.querySelector('#secret').textContent = a.attrs.href = 'https://example.test/s';
  a.hidden = false;
  assert.strictEqual(carried(shown, nth('a', 0), result()), 'https://example.test/s');
}
theFocusReturnsOnAnExactMatchOnly();
if (process.argv[3] === 'focus') {
  console.log('app.js focus: all checks passed');
  process.exit(0);
}

// the person's own action with text left in other fields: the page refreshes at once, and the text is there again
let c = page(resourcePage('n', true));
type(the(c, 'note'), 'half a no');
type(the(c, 'share'), 'bob');
answer(c.querySelector('button'), true, 200, '{"type":"reservation"}');
assert.deepStrictEqual(calls, [['trigger', 'place:changed']], 'success: the page is told to refresh');
assert.strictEqual(fetched, 1, 'nothing holds the refresh back');
c = arrive(resourcePage('n', false));
assert.deepStrictEqual(values(c), ['half a no', '', ''], 'the note keeps its text; the field of the released reservation took its text with it');
assert.strictEqual(fetched, 1);

// another's change while a field has text and the focus: the page refreshes and keeps text, focus and cursor
c = page(resourcePage('n', true));
type(the(c, 'share'), 'bo', 1);
ask('sse:change');
assert.strictEqual(fetched, 1);
c = arrive(resourcePage('their note', true));
let share = the(c, 'share');
assert.strictEqual(share.value, 'bo');
assert.strictEqual(document.activeElement, share);
assert.deepStrictEqual(share.focused, { preventScroll: true });
assert.deepStrictEqual([share.selectionStart, share.selectionEnd, share.selectionDirection], [1, 1, 'none']);
assert.strictEqual(the(c, 'note').value, 'their note', 'a field with nothing unsent shows what the server has');
share.setSelectionRange(0, 2, 'backward');
ask('sse:change');
share = the(arrive(resourcePage('their note', true)), 'share');
assert.deepStrictEqual([share.value, share.selectionStart, share.selectionEnd, share.selectionDirection], ['bo', 0, 2, 'backward'], 'a selection, and text carried over once is carried again');

// a field the change removed takes its text with it, and the focus goes nowhere
c = page(resourcePage('n', true));
type(the(c, 'hand_over'), 'carol', 5);
ask('sse:change');
c = arrive(resourcePage('n', false));
assert.deepStrictEqual(values(c), ['n', '', '']);
assert.strictEqual(document.activeElement, body);
ask('sse:change');
assert.strictEqual(the(arrive(resourcePage('n', true)), 'hand_over').value, '', 'the text does not come back with the field');

// a token's secret stays while the page refreshes under it; forms of the same request are told apart by their mark
c = page(adminPage(['person', 'read']));
type(c.querySelectorAll('form')[0].kids[0], '2027-01-16T09:00');
type(c.querySelectorAll('form')[1].kids[0], '2027-02-01T09:00');
answer(c.querySelectorAll('form')[0], true, 201, '{"secret":"place_abc"}');
assert.deepStrictEqual(secret(), ['place_abc', false]);
assert.strictEqual(fetched, 1, 'a new token is a change of the page: it refreshes');
c = arrive(adminPage(['person', 'read']));
assert.deepStrictEqual(secret(), ['place_abc', false], 'the secret is carried over');
assert.deepStrictEqual(values(c), ['', '2027-02-01T09:00'], 'the form that was sent shows what the server has, the other keeps its own');
ask('sse:change');
arrive(adminPage(['person', 'read']));
assert.deepStrictEqual(secret(), ['place_abc', false], 'also under another change');
c = page(adminPage([null, null]));
type(c.querySelectorAll('form')[0].kids[0], '2027-01-16T09:00');
ask('sse:change');
assert.deepStrictEqual(values(arrive(adminPage([null, null]))), ['', ''], 'two fields that nothing tells apart are carried nowhere');

// a refusal: its line and the text that was refused stay, until an action succeeds
c = page(resourcePage('n', true));
type(the(c, 'hand_over'), 'nobodyknown');
answer(the(c, 'hand_over').parent, false, 404, '{"error":{"code":"unknown-person","message":"hand_over: nobody of that name"}}');
assert.deepStrictEqual([line().textContent, line().hidden], ['unknown-person: hand_over: nobody of that name', false]);
assert.deepStrictEqual([calls, fetched], [[], 0], 'failure: nothing refreshes');
ask('sse:change');
c = arrive(resourcePage('n', true));
assert.deepStrictEqual([line().textContent, line().hidden], ['unknown-person: hand_over: nobody of that name', false], 'the line is carried over');
assert.strictEqual(the(c, 'hand_over').value, 'nobodyknown');
answer(c.querySelector('button'), false, 503, '<html>');
assert.strictEqual(line().textContent, '503: the server refused the request');
answer(c.querySelector('button'), false, 400, '{"error":{"code":"invalid","message":"<img src=x onerror=alert(1)>"}}');
assert.strictEqual(line().textContent, 'invalid: <img src=x onerror=alert(1)>', 'text is shown as text');
answer(c.querySelector('button'), true, 200, '{}');
arrive(resourcePage('n', false));
assert.strictEqual(line().hidden, true, 'the action that succeeds takes the line away');

// a form sent with success shows the server's value afterwards
c = page(resourcePage('old', true));
type(the(c, 'note'), ' new ');
answer(the(c, 'note').parent, true, 200, '{}');
assert.strictEqual(the(arrive(resourcePage('new', true)), 'note').value, 'new');

// the filters of the list, typed and not sent
c = page(listPage());
type(the(c, 'kind'), 'work');
the(c, 'state').value = 'free';
ask('sse:change');
assert.deepStrictEqual(values(arrive(listPage())), ['work', 'free']);

// a change that comes while a refresh is under way is asked for once more, and once only
page(resourcePage('n', true));
ask('sse:change');
ask('sse:change');
assert.strictEqual(fetched, 1, 'htmx drops the second');
arrive(resourcePage('n', true));
assert.deepStrictEqual([calls, fetched], [[['trigger', 'place:changed']], 2]);
arrive(resourcePage('n', true));
assert.strictEqual(fetched, 2);
assert.ok(capturing['sse:change'] && capturing['place:changed'], 'heard before htmx acts on them');
assert.strictEqual(window.htmx.config.defaultSettleDelay, 0, 'htmx wires the new content up at once');

// where an answer leads elsewhere, and what is not ours
c = page(resourcePage('n', true));
const create = form({ 'hx-post': '/api/v1/resources', 'data-after': 'goto:/' });
const plain = new Elt('div');
c.add(create, plain);
answer(create, true, 201, '{}');
answer(plain, true, 200, '{}');
assert.deepStrictEqual([calls, fetched], [[['goto', '/']], 0]);

// a request that could not be sent
c = page(resourcePage('n', true));
answer(c.querySelector('button'), false, 0);
assert.strictEqual(line().textContent, 'the server could not be reached');

// an answer that comes after a refresh has replaced its form is shown on the new content: a refusal ...
c = page(resourcePage('n', true));
type(the(c, 'hand_over'), 'nobodyknown');
let later = send(the(c, 'hand_over').parent);
ask('sse:change');
c = arrive(resourcePage('n', false));
later(false, 404, '{"error":{"code":"unknown-reservation","message":"it has ended"}}');
assert.deepStrictEqual([line().textContent, line().hidden], ['unknown-reservation: it has ended', false]);
ask('sse:change');
arrive(resourcePage('n', false));
assert.strictEqual(line().textContent, 'unknown-reservation: it has ended', 'and carried on from there');
c = page(resourcePage('n', true));
later = send(c.querySelector('button'));
ask('sse:change');
arrive(resourcePage('n', true));
later(false, 0);
assert.strictEqual(line().textContent, 'the server could not be reached');

// ... a new secret ...
c = page(adminPage(['person', 'read']));
type(c.querySelectorAll('form')[0].kids[0], '2027-01-16T09:00');
later = send(c.querySelectorAll('form')[0]);
ask('sse:change');
c = arrive(adminPage(['person', 'read']));
later(true, 201, '{"secret":"place_late"}');
assert.deepStrictEqual(secret(), ['place_late', false]);
c = arrive(adminPage(['person', 'read']));
assert.deepStrictEqual([secret(), values(c)], [['place_late', false], ['', '']], 'what was sent is no longer unsent in the form that took its place');

// ... and a success, which leaves what was typed into the new form since
c = page(resourcePage('old', true));
type(the(c, 'note'), 'mine');
later = send(the(c, 'note').parent);
ask('sse:change');
c = arrive(resourcePage('old', true));
type(the(c, 'note'), 'mine and more');
later(true, 200, '{}');
assert.strictEqual(the(arrive(resourcePage('mine', true)), 'note').value, 'mine and more');

// ... and what was typed while the answer was on its way was not sent: it stays
c = page(resourcePage('n', true));
type(the(c, 'share'), 'bob');
later = send(the(c, 'share').parent);
type(the(c, 'share'), 'bob carol');
later(true, 200, '{}');
assert.strictEqual(the(arrive(resourcePage('n', true)), 'share').value, 'bob carol', 'typed since sending');
c = page(resourcePage('old', true));
type(the(c, 'note'), 'new');
later = send(the(c, 'note').parent);
type(the(c, 'note'), 'old');
later(true, 200, '{}');
assert.strictEqual(the(arrive(resourcePage('new', true)), 'note').value, 'old', 'also back to what the page had given');
c = page(resourcePage('n', true));
type(the(c, 'share'), 'bob');
later = send(the(c, 'share').parent);
type(the(c, 'share'), 'bob carol');
ask('sse:change');
c = arrive(resourcePage('n', true));
later(true, 200, '{}');
assert.strictEqual(the(arrive(resourcePage('n', true)), 'share').value, 'bob carol', 'also where a refresh then replaced the form');

// a refresh that fails leaves the content and says so, until one succeeds
c = page(resourcePage('n', true));
for (const [status, text, why] of [
  [404, '<h1>Not possible</h1>', 'the server answered 404'],
  [401, '<h1>No login</h1>', 'the server answered 401'],
  [0, '', 'the server could not be reached'],
  [200, '<form id="login"></form>', 'the answer was not this page'],
]) {
  stale.hidden = true;
  ask('sse:change');
  assert.strictEqual(fail(status, text), false, 'the content stays: ' + status);
  assert.strictEqual(stale.hidden, false, why);
  assert.ok(stale.textContent.includes(why), stale.textContent);
  assert.strictEqual(line().hidden, true, 'a refresh that failed is no refusal');
}
answer(c.querySelector('button'), false, 503, '<html>');
assert.strictEqual(stale.hidden, false, 'an action does not take the line away');
ask('sse:change');
arrive(resourcePage('n', true));
assert.strictEqual(stale.hidden, true);

// The stream of changes breaks and comes back. As read in assets/vendor/sse.js: `htmx:sseError` at every error of the
// stream, `htmx:sseOpen` whenever it opens; a stream the extension makes anew does not ask for what it missed.
c = page(resourcePage('n', true));
tell(body, 'htmx:sseOpen', {});
assert.deepStrictEqual([stale.hidden, fetched], [true, 0], 'the first opening asks for nothing');
tell(body, 'htmx:sseError', {});
assert.strictEqual(stale.hidden, false);
assert.ok(stale.textContent.includes('the stream of changes broke'), stale.textContent);
answer(c.querySelector('button'), true, 200, '{}');
arrive(resourcePage('n', false));
assert.strictEqual(stale.hidden, false, 'a refresh does not take the line away while the stream is broken');
tell(body, 'htmx:sseError', {});
tell(body, 'htmx:sseOpen', {});
assert.strictEqual(fetched, 2, 'the stream is back: one refresh');
arrive(resourcePage('n', false));
assert.strictEqual(stale.hidden, true);
tell(body, 'htmx:sseOpen', {});
assert.strictEqual(fetched, 2);

console.log('app.js: all checks passed');
