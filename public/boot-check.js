// If the app's code fails to load at all (so React never renders), show a way out instead of a
// blank window. Kept as a separate file because the CSP doesn't allow inline scripts.
setTimeout(function () {
  var root = document.getElementById("root");
  if (!root || root.childElementCount > 0) return;
  root.innerHTML =
    '<div style="height:100%;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:12px;' +
    'font-family:Segoe UI,system-ui,sans-serif;color:#e8eaf0;text-align:center;padding:40px">' +
    '<h2 style="margin:0">Shelf didn’t start properly</h2>' +
    '<p style="margin:0;color:#9097a6">Your library is safe. Reloading usually fixes this.</p>' +
    '<button id="boot-reload" style="height:38px;padding:0 18px;border:0;border-radius:8px;background:#8b6cff;' +
    'color:#fff;font:inherit;font-weight:600;cursor:pointer">Reload Shelf</button></div>';
  document.getElementById("boot-reload").onclick = function () {
    location.reload();
  };
}, 5000);
