"use strict";

const picker = document.querySelector("[data-language-picker]");

// Read the current URL at activation time, since the catalogue search and HTMX
// can change it without a page load.
function addReturnState(event) {
  const button = event.target instanceof Element && event.target.closest("[data-language-button]");
  if (!button) return;
  const destination = new URL(button.href);
  const from = button.dataset.languageButton;
  destination.searchParams.set("from", from + (from === "/" && button.hasAttribute("data-language-home")
    ? "" : location.search + location.hash));
  button.href = destination.href;
}
for (const event of ["pointerdown", "focusin", "click", "auxclick"]) {
  document.addEventListener(event, addReturnState);
}

if (picker) {
  const input = picker.querySelector("input");
  const cards = [...picker.querySelectorAll("[data-language-card]")];
  const back = picker.querySelector("[data-language-back]");
  const currentLocale = new URL(back.href).pathname.split("/")[1];
  const status = picker.querySelector("[role=status]");
  const empty = picker.querySelector("[data-no-languages]");
  const normalize = value => value.normalize("NFKD").toLowerCase()
    .replace(/\p{M}/gu, "").replace(/[-_()]/g, " ").trim();
  const names = cards.map(card => normalize(card.textContent + " " + card.dataset.languageTag));
  input.closest("[data-language-search]").hidden = false;

  function filter() {
    const terms = normalize(input.value).split(/\s+/);
    let count = 0;
    for (const [index, card] of cards.entries()) {
      card.hidden = !terms.every(term => names[index].includes(term));
      if (!card.hidden) count++;
    }
    empty.hidden = count !== 0;
    status.textContent = count
      ? (count === 1 ? status.dataset.oneResult : status.dataset.results).replace("{count}", String(count))
      : empty.textContent.trim();
  }
  input.addEventListener("input", filter);
  filter();

  const from = new URLSearchParams(location.search).get("from");
  // Only accept site-local paths. The generated index also checks that the
  // equivalent page exists in the destination locale.
  if (from && from.startsWith("/") && !from.startsWith("//") && !/[\\\u0000-\u001f]/.test(from)) {
    const source = new URL(from, location.origin);
    if (source.origin === location.origin) {
      let ready = false;
      const readJSON = (path, fallback) => fetch(path)
        .then(response => response.ok ? response.json() : fallback).catch(() => fallback);
      const anchorPath = picker.dataset.languageAnchors;
      const routes = Promise.all([
        readJSON("/assets/language-routes.json", []),
        anchorPath && source.hash ? readJSON(anchorPath, {}) : {},
      ]).then(([paths, anchorRoutes]) => {
        const available = new Set(paths);
        const anchors = anchorRoutes[source.pathname.replace(/^\/|\/$/g, "")] ?? {};
        let original = source.hash.slice(1);
        try { original = decodeURIComponent(original); } catch { /* Leave a malformed fragment unchanged. */ }
        const english = anchors[currentLocale]?.find(pair => pair[1] === original)?.[0] ?? original;
        const links = [...cards.map(card => card.querySelector("a")), back];
        for (const link of links) {
          const home = new URL(link.href);
          const locale = home.pathname.split("/")[1];
          const path = home.pathname.slice(0, -1) + source.pathname;
          const target = [path, path.endsWith("/") ? path.slice(0, -1) : path + "/", path + ".html"]
            .find(candidate => available.has(candidate));
          if (target) {
            home.pathname = target;
            home.search = source.search;
            const translated = anchors[locale]?.find(pair => pair[0] === english)?.[1];
            home.hash = anchorPath && source.hash && locale !== currentLocale ? translated ?? english : source.hash;
            link.href = home.href;
          }
        }
      })
      .catch(() => { /* The static links still open each language's home. */ })
      .finally(() => { ready = true; });
      picker.addEventListener("click", event => {
        const link = event.target instanceof Element && event.target.closest("a");
        if (ready || !link || event.defaultPrevented || event.button !== 0 ||
            event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        routes.then(() => location.assign(link.href));
      });
    }
  }
}
