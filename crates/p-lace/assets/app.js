'use strict';
// What htmx does not do for us, and nothing else (no inline script is allowed: Content-Security-Policy).
//
// - The API wants `Content-Type: application/json` on everything that changes something (cross-site requests), and
//   typed members (a time, a list, a number); htmx sends forms as url-encoded text. `place-json` is the few lines of
//   our own extension that does it (instead of a third vendored file, `json-enc`, which cannot convert types).
// - What to do with the answer of such a request: show a refusal, show a token's secret once, go to a page, or tell the
//   page to refresh itself (the page's `#content` re-fetches on `place:changed` and on the server's events).
// - A refresh replaces `#content` at every change. What the person has on the page and the server does not is carried
//   over into the new content: unsent text, the focus (of a field, a button or a link) and the cursor, a secret shown
//   once, the line of the last refusal.
//   An answer that comes after its form was replaced goes to the new content; a refresh that fails is said so, and so
//   is a broken stream of changes.
// - Times in the browser's time zone.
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
    else if (type === 'number') { body[name] = Number(raw); }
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
      try { return JSON.stringify(payload(elt)); } catch (e) {
        // An action must not run without what was typed: the server refuses what is no JSON.
        return elt.getAttribute && elt.getAttribute('data-after') === 'result' ? 'not JSON' : '{}';
      }
    }
  };

  function isContent(el) { return !!el && el.id === 'content'; }

  // Whether an event tells of the refresh. By its request: once the refresh has replaced `#content`, htmx tells of
  // its end on a parent.
  function ofRefresh(evt) {
    var config = evt.detail.requestConfig;
    return !!config && isContent(config.elt);
  }

  // On the line of the box `elt` is in; of the page, where a refresh has taken `elt` out of it.
  function show(elt, text) {
    var box = (elt.isConnected !== false && elt.closest && elt.closest('[data-box]')) || document;
    var out = box.querySelector('.error');
    if (out) { out.textContent = text; out.hidden = !text; }
  }

  // `link`: the value is a URL to open, if it is a web one.
  function reveal(root, secret, link) {
    var s = root.querySelector('#secret');
    if (!s) { return; }
    s.textContent = secret;
    var box = s.closest('[data-secret-box]');
    box.hidden = false;
    var a = box.querySelector && box.querySelector('[data-open]');
    if (!a) { return; }
    var web = !!link && /^https?:\/\//i.test(secret);
    a.hidden = !web;
    if (web) { a.setAttribute('href', secret); } else { a.removeAttribute('href'); }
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

  // The change htmx sends for an element itself: method and address. Null where it has none of its own.
  function hxRequest(el) {
    var request = null;
    ['hx-post', 'hx-put', 'hx-patch', 'hx-delete'].forEach(function (verb) {
      if (el.hasAttribute(verb)) { request = [verb, el.getAttribute(verb)]; }
    });
    return request;
  }

  // The same form before and after a refresh: its request, and `data-form` where two forms make the same request.
  function formKey(form) {
    var request = hxRequest(form) || [form.getAttribute('method'), form.getAttribute('action')];
    return JSON.stringify(request.concat(form.getAttribute('data-form')));
  }

  // The buttons and links under `root`, each with what makes it the same one before and after a refresh: a button its
  // request (its own, or that of the form it submits), `data-form` and `data-json`; a link its `href`.
  function controls(root) {
    var found = [];
    Array.prototype.forEach.call(root.querySelectorAll('button'), function (el) {
      var own = hxRequest(el);
      var type = el.getAttribute('type');
      var form = own || type === 'button' || type === 'reset' ? null : el.closest('form');
      if (!own && !form) { return; }
      var request = own ? JSON.stringify(own.concat(el.getAttribute('data-form'))) : formKey(form);
      found.push({ el: el, key: JSON.stringify(['button', request, el.getAttribute('data-json')]) });
    });
    Array.prototype.forEach.call(root.querySelectorAll('a'), function (el) {
      var href = el.getAttribute('href');
      if (href !== null) { found.push({ el: el, key: JSON.stringify(['link', href]) }); }
    });
    return found;
  }

  // The fields under `root` by what tells each apart: its form and its name. A key that two fields share tells
  // neither apart: they are carried nowhere.
  function fields(root) {
    var by = {};
    root.querySelectorAll('[name]').forEach(function (el) {
      var form = el.closest('form');
      if (!form) { return; }
      var key = formKey(form) + el.getAttribute('name');
      by[key] = key in by ? null : el;
    });
    return by;
  }

  // What stands in a field, what the server gave it, and that the server now has what stands in it.
  function held(el) { return el.type === 'checkbox' ? el.checked : el.value; }
  function given(el) {
    if (el.type === 'checkbox') { return el.defaultChecked; }
    if (!el.options) { return el.defaultValue; }
    var first = Array.prototype.filter.call(el.options, function (o) { return o.defaultSelected; })[0] || el.options[0];
    return first ? first.value : '';
  }
  function sent(el) {
    el.typedSince = false;
    if (el.type === 'checkbox') { el.defaultChecked = el.checked; }
    else if (el.options) { Array.prototype.forEach.call(el.options, function (o) { o.defaultSelected = o.selected; }); }
    else { el.defaultValue = el.value; }
  }

  // The named fields of a form as it is sent, each with what it holds.
  function asSent(elt) {
    return Array.prototype.map.call(elt.querySelectorAll('[name]'), function (el) { return { el: el, held: held(el) }; });
  }

  // A form sent with success: a field that still holds what was sent shows what the server has from here on. What was
  // typed since stays unsent. Where a refresh has replaced the form, the fields are those now in its place.
  function settle(elt, was) {
    var now = null;
    if (elt.isConnected === false) {
      var content = document.getElementById('content');
      if (!content) { return; }
      now = fields(content);
    }
    was.forEach(function (w) {
      var el = now ? now[formKey(elt) + w.el.getAttribute('name')] : w.el;
      if (!el) { return; }
      if (held(el) === w.held) { sent(el); }
      // Unsent even where it is back at what the page had given.
      else if (!now) { el.typedSince = true; }
    });
  }

  // What the person has in `content` and the server does not.
  function take(content) {
    var by = fields(content);
    var kept = { text: {}, focus: null, control: null, secret: null, link: false, refusal: null };
    Object.keys(by).forEach(function (key) {
      var el = by[key];
      if (!el) { return; }
      if (el.typedSince || held(el) !== given(el)) { kept.text[key] = held(el); }
      if (el === document.activeElement) {
        kept.focus = { key: key, range: null };
        try { kept.focus.range = [el.selectionStart, el.selectionEnd, el.selectionDirection]; } catch (e) { /* no cursor */ }
      }
    });
    controls(content).forEach(function (c) {
      if (c.el === document.activeElement) { kept.control = c.key; }
    });
    var s = content.querySelector('#secret');
    if (s && !s.closest('[data-secret-box]').hidden) {
      kept.secret = s.textContent;
      var open = content.querySelector('[data-open]');
      kept.link = !!open && !open.hidden;
    }
    var line = content.querySelector('.error');
    if (line && !line.hidden) { kept.refusal = line.textContent; }
    return kept;
  }

  // Into the new content. A field the change removed takes its text with it, and the focus then goes nowhere.
  function give(content, kept) {
    var by = fields(content);
    Object.keys(kept.text).forEach(function (key) {
      var el = by[key];
      if (!el) { return; }
      if (el.type === 'checkbox') { el.checked = kept.text[key]; } else { el.value = kept.text[key]; }
    });
    var el = kept.focus && by[kept.focus.key];
    if (el) {
      el.focus({ preventScroll: true });
      var range = kept.focus.range;
      if (range && typeof range[0] === 'number') {
        try { el.setSelectionRange(range[0], range[1], range[2]); } catch (e) { /* no cursor */ }
      }
    }
    if (kept.secret !== null) { reveal(content, kept.secret, kept.link); }
    var line = content.querySelector('.error');
    if (line && kept.refusal !== null) { line.textContent = kept.refusal; line.hidden = false; }
    // Enter presses what has the focus, and most buttons act at once: exactly one match, or the focus goes nowhere.
    // After the secret, whose link has its address only then.
    if (kept.control !== null) {
      var same = controls(content).filter(function (c) { return c.key === kept.control; });
      if (same.length === 1) { same[0].el.focus({ preventScroll: true }); }
    }
  }

  function answered(evt) {
    var elt = evt.detail.elt;
    if (!elt || !elt.hasAttribute || !elt.hasAttribute('data-act')) { return; }
    var xhr = evt.detail.xhr;
    var data = {};
    try { data = JSON.parse(xhr.responseText); } catch (e) { data = {}; }
    if (!evt.detail.successful) {
      var e = data && data.error ? data.error : {};
      show(elt, xhr.status ? (e.code || String(xhr.status)) + ': ' + (e.message || 'the server refused the request')
        : 'the server could not be reached');
      return;
    }
    show(elt, '');
    var after = elt.getAttribute('data-after') || 'refresh';
    if (after.indexOf('goto:') === 0) {
      window.location.assign(after.slice(5));
      return;
    }
    if (after === 'secret') { reveal(document, data.secret); }
    if (after === 'result' && typeof data.result === 'string') {
      reveal(document, data.result, data.result_kind === 'url' || data.result_kind === 'secret-url');
    }
    settle(elt, evt.detail.requestConfig.asSent);
    window.htmx.trigger(document.body, 'place:changed');
  }

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = { member: member, payload: payload, extension: extension, answered: answered };
  }
  if (typeof window === 'undefined') { return; }

  if (window.htmx) {
    window.htmx.defineExtension('place-json', extension);
    // htmx wires new content up when it settles. No pause before that: a change that came in it would be lost.
    window.htmx.config.defaultSettleDelay = 0;
  }
  document.addEventListener('DOMContentLoaded', localTimes);
  document.addEventListener('htmx:afterSettle', localTimes);
  // A refresh that failed leaves the content as it is. A line outside what refreshes says so until one succeeds; it is
  // no refusal of an action. An empty `why` takes it away.
  function stale(why) {
    var out = document.getElementById('stale');
    if (!out) { return; }
    out.textContent = why ? 'Not refreshed: ' + why + '. What is shown may be out of date; reload the page.' : '';
    out.hidden = !why;
  }
  document.addEventListener('htmx:responseError', function (evt) {
    if (ofRefresh(evt)) { stale('the server answered ' + evt.detail.xhr.status); }
  });
  document.addEventListener('htmx:sendError', function (evt) {
    if (ofRefresh(evt)) { stale('the server could not be reached'); }
  });

  // While the stream of changes is broken, changes go unheard, and a stream the extension makes anew does not ask for
  // what it missed: one refresh when it is back.
  var broken = false;
  var BROKEN = 'the stream of changes broke';
  document.addEventListener('htmx:sseError', function () {
    broken = true;
    stale(BROKEN);
  });
  document.addEventListener('htmx:sseOpen', function () {
    if (!broken) { return; }
    broken = false;
    window.htmx.trigger(document.body, 'place:changed');
  });

  var kept = null;
  document.addEventListener('htmx:beforeSwap', function (evt) {
    // An answer without `#content` (a proxy's login page, say) would take the content away.
    if (ofRefresh(evt) && evt.detail.shouldSwap && !/\sid="content"/.test(evt.detail.serverResponse)) {
      evt.detail.shouldSwap = false;
      stale('the answer was not this page (the login may have lapsed)');
    }
    kept = isContent(evt.detail.target) ? take(evt.detail.target) : null;
  });
  document.addEventListener('htmx:afterSwap', function (evt) {
    if (ofRefresh(evt)) { stale(broken ? BROKEN : ''); }
    var content = document.getElementById('content');
    if (kept && content) { give(content, kept); }
    kept = null;
  });

  // htmx drops a change that comes while a refresh is under way, with the content that refresh replaces. It is asked
  // for once more when the refresh is done.
  var under = false;
  var missed = false;
  function changed() {
    if (under) { missed = true; }
  }
  // Capturing: heard before htmx starts the refresh this very event asks for.
  document.addEventListener('sse:change', changed, true);
  document.addEventListener('place:changed', changed, true);
  document.addEventListener('htmx:beforeRequest', function (evt) {
    if (ofRefresh(evt)) { under = true; return; }
    // An action's answer is heard at its element: one a refresh has replaced by then tells the document nothing.
    // (Adding the same listener again adds none.)
    var elt = evt.detail.elt;
    if (elt && elt.hasAttribute && elt.hasAttribute('data-act')) {
      // htmx reads the fields right after telling this: what is typed from here on is not sent.
      evt.detail.requestConfig.asSent = asSent(elt);
      elt.addEventListener('htmx:afterRequest', answered);
    }
  });
  document.addEventListener('htmx:afterRequest', function (evt) {
    if (!ofRefresh(evt)) { return; }
    under = false;
    if (missed) {
      window.htmx.trigger(document.body, 'place:changed');
      // After the trigger, so that its own event never counts as missed.
      missed = false;
    }
  });
})();
