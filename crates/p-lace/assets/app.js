'use strict';
// The page's own script: no inline script is allowed (Content-Security-Policy), and the API wants
// `Content-Type: application/json` on everything that changes something (cross-site requests), which a plain
// HTML form cannot send. Forms and buttons carry what to send as data-* attributes; this file sends it.
(function () {
  function localTimes() {
    document.querySelectorAll('time[datetime]').forEach(function (t) {
      var d = new Date(t.getAttribute('datetime'));
      if (!isNaN(d.getTime())) {
        t.title = t.getAttribute('datetime');
        t.textContent = d.toLocaleString();
      }
    });
  }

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

  function collect(form) {
    var body = {};
    form.querySelectorAll('[name]').forEach(function (el) { member(el, body); });
    return body;
  }

  function show(el, text) {
    var box = el.closest('[data-box]') || document;
    var out = box.querySelector('.error') || document.querySelector('.error');
    if (out) { out.textContent = text; out.hidden = !text; }
  }

  function send(el, method, url, body) {
    show(el, '');
    return fetch(url, {
      method: method,
      credentials: 'same-origin',
      headers: { 'Content-Type': 'application/json', 'Accept': 'application/json' },
      body: JSON.stringify(body)
    }).then(function (res) {
      return res.json().catch(function () { return {}; }).then(function (data) {
        if (!res.ok) {
          var e = data && data.error ? data.error : {};
          show(el, (e.code || String(res.status)) + ': ' + (e.message || 'the server refused the request'));
          return;
        }
        var after = el.getAttribute('data-after') || 'reload';
        if (after === 'secret') {
          var s = document.getElementById('secret');
          if (s) { s.textContent = data.secret; s.closest('[data-secret-box]').hidden = false; }
        } else if (after.indexOf('goto:') === 0) {
          window.location.assign(after.slice(5));
        } else {
          window.location.reload();
        }
      });
    }).catch(function () { show(el, 'the server could not be reached'); });
  }

  document.addEventListener('submit', function (ev) {
    var form = ev.target.closest('form[data-api]');
    if (!form) { return; }
    ev.preventDefault();
    var body;
    try { body = collect(form); } catch (e) { show(form, 'a value is not valid'); return; }
    send(form, form.getAttribute('data-method') || 'POST', form.getAttribute('data-api'), body);
  });

  document.addEventListener('click', function (ev) {
    var b = ev.target.closest('button[data-api]');
    if (!b || b.form) { return; }
    var ask = b.getAttribute('data-confirm');
    if (ask && !window.confirm(ask)) { return; }
    var body = {};
    var extra = b.getAttribute('data-json');
    if (extra) { try { body = JSON.parse(extra); } catch (e) { return; } }
    send(b, b.getAttribute('data-method') || 'DELETE', b.getAttribute('data-api'), body);
  });

  document.addEventListener('input', function (ev) {
    var f = ev.target.closest('form');
    if (f) { f.classList.add('dirty'); }
  });

  localTimes();

  // Live: the register changed somewhere; show it, unless someone is typing.
  if (document.body && document.body.hasAttribute('data-live') && window.EventSource) {
    var timer = null;
    var source = new EventSource('/api/v1/events');
    source.addEventListener('change', function () {
      if (timer) { window.clearTimeout(timer); }
      timer = window.setTimeout(function () {
        if (!document.querySelector('form.dirty') && !document.querySelector('input:focus, textarea:focus, select:focus')) {
          window.location.reload();
        }
      }, 400);
    });
  }
})();
