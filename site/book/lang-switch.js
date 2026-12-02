// Adds an EN / PT link to the book's menu bar that opens the same page in the
// other language. Both books use the same file names, so only the language
// folder in the path changes (…/docs/en/x.html <-> …/docs/pt-BR/x.html).
(function () {
  var path = window.location.pathname;
  var m = path.match(/^(.*\/docs\/)(en|pt-BR)(\/.*)?$/);
  if (!m) return;
  var other = m[2] === "en" ? "pt-BR" : "en";
  var link = document.createElement("a");
  link.href = m[1] + other + (m[3] || "/");
  link.textContent = other === "en" ? "EN" : "PT";
  link.title = other === "en" ? "Read in English" : "Ler em português";
  link.setAttribute("hreflang", other);
  link.setAttribute("lang", other);
  link.style.cssText = "font-weight:600;font-size:1.4rem;margin:0 8px;text-decoration:none;";
  var home = document.createElement("a");
  home.href = m[1].replace(/docs\/$/, "") + (m[2] === "pt-BR" ? "pt-BR/" : "");
  home.title = m[2] === "en" ? "StructureCraft home" : "Página inicial";
  home.setAttribute("aria-label", home.title);
  home.textContent = "⌂";
  home.style.cssText = link.style.cssText;
  var buttons = document.querySelector(".right-buttons");
  if (buttons) {
    buttons.prepend(link);
    buttons.prepend(home);
  }
})();
