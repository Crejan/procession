'use strict';
// What htmx does not do for us, and nothing else (no inline script is allowed: Content-Security-Policy).
//
// 1. The API wants `Content-Type: application/json` on everything that changes something (cross-site requests), and
//    typed members (a time, a list, a number); htmx sends forms as url-encoded text. `place-json` is the few lines of
//    our own extension that does it (instead of a third vendored file, `json-enc`, which cannot convert types).
// 2. What to do with the answer of such a request: show a refusal, show a token's secret once, go to a page, or tell the
//    page to refresh itself (the page's `#content` re-fetches on `place:changed` and on the server's events).
// 3. Times in the browser's time zone, and not refreshing a page under someone who is typing.
(function () {
  function member(el, body) {
    var name = el.getAttribute('name');
    if (!name) { return; }
    var type = el.getAttribute('data-type') || 'text';
    var raw = el.type === 'checkbox' ? el.checked : el.value;
    var prefix = el.getAttribute('data-prefix');
    if (prefix && raw !== '') { raw = prefix + raw; }
    if (type === 'bool') { body[name] = !!raw; return; }
    if (raw === '' || raw === undefined) {
      if (el.hasAttribute('data-null-empty')) { body[name] = null; }
      return;
    }
    if (type === 'int') { body[name] = parseInt(raw, 10); }
    else if (type === 'time') { body[name] = new Date(raw).toISOString(); }
    else if (type === 'list') { body[name] = String(raw).split(/[\s,]+/).filter(function (s) { return s.length > 0; }); }
    else if (type === 'json') { body[name] = JSON.parse(raw); }
    else { body[name] = raw; }
  }

  // The JSON a form or a button stands for: a form's named fields, or a button's `data-json`, or `{}`.
  function payload(elt) {
    var body = {};
    if (elt.getAttribute && elt.getAttribute('data-json')) { return JSON.parse(elt.getAttribute('data-json')); }
    if (elt.querySelectorAll) {
      elt.querySelectorAll('[name]').forEach(function (el) { member(el, body); });
    }
    return body;
  }

  var extension = {
    onEvent: function (name, evt) {
      if (name === 'htmx:configRequest' && evt.detail.verb !== 'get') {
        evt.detail.headers['Content-Type'] = 'application/json';
      }
      return true;
    },
    encodeParameters: function (xhr, parameters, elt) {
      xhr.overrideMimeType('text/json');
      try { return JSON.stringify(payload(elt)); } catch (e) { return '{}'; }
    }
  };

  function show(elt, text) {
    var box = (elt.closest && elt.closest('[data-box]')) || document;
    var out = box.querySelector('.error');
    if (out) { out.textContent = text; out.hidden = !text; }
  }

  function localTimes() {
    document.querySelectorAll('time[datetime]').forEach(function (t) {
      var d = new Date(t.getAttribute('datetime'));
      if (!isNaN(d.getTime())) {
        t.title = t.getAttribute('datetime');
        t.textContent = d.toLocaleString();
      }
    });
  }

  function typing() {
    return !!document.querySelector('form.dirty') || !!document.querySelector('input:focus, textarea:focus, select:focus');
  }

  function answered(evt) {
    var elt = evt.detail.elt;
    if (!elt || !elt.hasAttribute || !elt.hasAttribute('data-act')) { return; }
    var xhr = evt.detail.xhr;
    var data = {};
    try { data = JSON.parse(xhr.responseText); } catch (e) { data = {}; }
    if (!evt.detail.successful) {
      var e = data && data.error ? data.error : {};
      show(elt, (e.code || String(xhr.status)) + ': ' + (e.message || 'the server refused the request'));
      return;
    }
    show(elt, '');
    var after = elt.getAttribute('data-after') || 'refresh';
    if (after === 'secret') {
      var s = document.getElementById('secret');
      if (s) { s.textContent = data.secret; s.closest('[data-secret-box]').hidden = false; }
    } else if (after.indexOf('goto:') === 0) {
      window.location.assign(after.slice(5));
      return;
    }
    var form = elt.closest && elt.closest('form');
    if (form) { form.classList.remove('dirty'); }
    if (after !== 'secret') { window.htmx.trigger(document.body, 'place:changed'); }
  }

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = { member: member, payload: payload, extension: extension, answered: answered };
  }
  if (typeof window === 'undefined') { return; }

  if (window.htmx) {
    window.htmx.defineExtension('place-json', extension);
  }
  document.addEventListener('DOMContentLoaded', localTimes);
  document.addEventListener('htmx:afterSettle', localTimes);
  document.addEventListener('htmx:afterRequest', answered);
  document.addEventListener('htmx:sendError', function (evt) {
    if (evt.detail.elt) { show(evt.detail.elt, 'the server could not be reached'); }
  });
  // A refresh of the page's content (from the server's events) never takes the page from under someone who is typing.
  document.addEventListener('htmx:beforeRequest', function (evt) {
    if (evt.detail.elt && evt.detail.elt.id === 'content' && typing()) { evt.preventDefault(); }
  });
  document.addEventListener('input', function (ev) {
    var f = ev.target.closest && ev.target.closest('form');
    if (f) { f.classList.add('dirty'); }
  });
})();
