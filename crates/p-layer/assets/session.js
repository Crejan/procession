// The browser session of `player web`: the secret of the session comes in the fragment of the address, is kept in
// this tab's session storage and taken out of the address, and goes with each request the page makes as a header.
(function () {
  var key = "player-session";
  var secret = location.hash.slice(1);
  if (secret) {
    sessionStorage.setItem(key, secret);
    history.replaceState(null, "", location.pathname + location.search);
  }
  document.addEventListener("htmx:configRequest", function (event) {
    var kept = sessionStorage.getItem(key);
    if (kept) {
      event.detail.headers["X-Player-Session"] = kept;
    }
  });
})();
// An answer of 4xx that is a fragment (no session, a refused change) is shown where the page asked for it.
document.addEventListener("htmx:beforeSwap", function (event) {
  var status = event.detail.xhr.status;
  var type = event.detail.xhr.getResponseHeader("Content-Type") || "";
  if (status >= 400 && status < 500 && type.indexOf("text/html") === 0) {
    event.detail.shouldSwap = true;
    event.detail.isError = false;
  }
});
