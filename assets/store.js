const artwork = ".icon img, .feature-image, .shots img";
document.addEventListener("error", (event) => {
  if (event.target instanceof HTMLImageElement && event.target.matches(artwork)) {
    event.target.hidden = true;
  }
}, true);
for (const image of document.querySelectorAll(artwork)) {
  if (image.complete && !image.naturalWidth) image.hidden = true;
}

const categories = document.querySelector(".categories");
if (categories && matchMedia("(min-width: 881px)").matches) {
  categories.open = true;
}

if (document.getElementById("store-data")) {
  try {
    const { default: init } = await import("./web_store.js");
    await init();
  } catch (error) {
    console.warn("Store search could not start", error);
    const message = document.getElementById("search-unavailable");
    if (message) message.hidden = false;
  }
}
