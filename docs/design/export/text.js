// Fills every UI text from strings.js. Add ?keys to a page's address to see the key of each text instead.
(function () {
  var keys = /[?&]keys/.test(location.search), S = window.MM_STRINGS || {};
  document.querySelectorAll('[data-t]').forEach(function (e) {
    var k = e.dataset.t, i = +(e.dataset.i || 0);
    e.textContent = keys ? ('rest' in e.dataset ? '' : '[' + k + ']') : (String(S[k] || k).split(/%\{\w+\}/)[i] || '');
  });
  if (keys) document.querySelectorAll('a[href$=".html"]').forEach(function (a) { a.href += '?keys'; });
})();
