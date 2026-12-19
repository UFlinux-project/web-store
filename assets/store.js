const artwork = ".icon img, .feature-image, .shots img";
// A picture that will not arrive is taken out of the document, not hidden in place. What was
// behind it — the tile's monogram, a feature card's icon, the whole screenshot strip once its
// last picture is gone — is an element the page emitted, and the stylesheet uncovers it the
// moment the picture leaves. Hiding instead would leave the cell empty and the fallback
// waiting for a selector nobody can see in the markup.
const drop = (image) => image.remove();
document.addEventListener("error", (event) => {
  if (event.target instanceof HTMLImageElement && event.target.matches(artwork)) {
    drop(event.target);
  }
}, true);
for (const image of document.querySelectorAll(artwork)) {
  if (image.complete && !image.naturalWidth) drop(image);
}

const categories = document.querySelector(".categories");
if (categories && matchMedia("(min-width: 881px)").matches) {
  categories.open = true;
}

if (typeof htmx !== "undefined") {
  const enableCardPreloading = (container) => {
    for (const card of container.querySelectorAll(".card-link:not([hx-preload])")) {
      card.setAttribute("hx-get", card.getAttribute("href"));
      card.setAttribute("hx-trigger", "none");
      card.setAttribute("hx-preload", "mouseover");
      htmx.process(card);
    }
  };
  enableCardPreloading(document);
  const results = document.getElementById("results");
  if (results) {
    // Search and pagination insert cards outside the htmx swap lifecycle.
    new MutationObserver(() => enableCardPreloading(results)).observe(results, { childList: true });
  }
}

if (document.getElementById("store-data")) {
  try {
    const version = new URL(import.meta.url).search;
    const { default: init } = await import(`./web_store.js${version}`);
    await init({ module_or_path: new URL(`./web_store_bg.wasm${version}`, import.meta.url) });
    const sentinel = document.getElementById("load-sentinel");
    const results = document.getElementById("results");
    if (sentinel && results) {
      const observer = new IntersectionObserver((entries) => {
        if (entries.at(-1)?.isIntersecting && !sentinel.classList.contains("hidden")) {
          sentinel.dispatchEvent(new Event("store:load-next"));
        }
      }, { rootMargin: "0px 0px 360px 0px" });
      observer.observe(sentinel);
      // Recheck after drawing a batch, even if the sentinel stayed in view.
      new MutationObserver(() => {
        observer.unobserve(sentinel);
        observer.observe(sentinel);
      }).observe(results, { childList: true });
    }
  } catch (error) {
    console.warn("Store search could not start", error);
    const message = document.getElementById("search-unavailable");
    if (message) message.hidden = false;
  }
}
