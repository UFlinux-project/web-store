//! Interactive search and pagination over the application's static catalogue.

use std::cell::RefCell;

use shared::index::Rows;
use shared::locale::Locale;
use shared::search;
use ufstore_catalog::CatalogView;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Document, Element, HtmlInputElement, Response, UrlSearchParams, Window};

#[derive(serde::Deserialize)]
struct Manifest {
    root: String,
    apps: String,
    #[serde(default)]
    locale: String,
    shown: usize,
    filter: Option<String>,
}

struct App {
    window: Window,
    document: Document,
    manifest: Manifest,
    locale: Locale,
    query: String,
    override_filter: Option<String>,
    rows: Option<Rows>,
    matched: Vec<usize>,
    drawn: usize,
    timer: Option<i32>,
    debounce: Closure<dyn FnMut()>,
    loading: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

#[wasm_bindgen(start)]
pub fn start() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let Some(json) = document
        .get_element_by_id("store-data")
        .and_then(|node| node.text_content())
    else {
        return;
    };
    let (Ok(manifest), Some(input)) = (
        serde_json::from_str::<Manifest>(&json),
        document
            .get_element_by_id("query")
            .and_then(|node| node.dyn_into::<HtmlInputElement>().ok()),
    ) else {
        return;
    };
    let params = window
        .location()
        .search()
        .ok()
        .and_then(|value| UrlSearchParams::new_with_str(&value).ok());
    let param = |name| {
        params
            .as_ref()
            .and_then(|p| p.get(name))
            .filter(|value| !value.is_empty())
    };
    let query = param("q").unwrap_or_default();
    input.set_value(&query);
    let locale = if manifest.locale == "cs" {
        Locale::Cs
    } else {
        Locale::En
    };
    APP.set(Some(App {
        window,
        document: document.clone(),
        manifest,
        locale,
        query,
        override_filter: param("filter"),
        rows: None,
        matched: Vec::new(),
        drawn: 0,
        timer: None,
        debounce: Closure::new(|| {
            with_app(|app| {
                app.timer = None;
                app.apply();
            })
        }),
        loading: false,
    }));

    let typing = input.clone();
    listen(&input, "input", move |_| {
        with_app(|app| {
            app.query = typing.value().trim().to_string();
            app.cancel_timer();
            app.timer = app
                .window
                .set_timeout_with_callback_and_timeout_and_arguments_0(
                    app.debounce.as_ref().unchecked_ref(),
                    120,
                )
                .ok();
        });
    });
    if let Some(form) = document.get_element_by_id("search") {
        listen(&form, "submit", move |event| {
            event.prevent_default();
            with_app(|app| {
                app.query = input.value().trim().to_string();
                app.cancel_timer();
                app.apply();
            });
        });
    }
    if let Some(sentinel) = document.get_element_by_id("load-sentinel") {
        listen(&sentinel, "store:load-next", |_| with_app(App::load_next));
    }
    if let Some(retry) = document.get_element_by_id("retry") {
        listen(&retry, "click", |_| with_app(App::fetch));
    }
    with_app(|app| {
        app.update_view();
        app.fetch();
    });
}

fn listen(node: &Element, event: &str, callback: impl FnMut(web_sys::Event) + 'static) {
    let closure = Closure::new(callback);
    if node
        .add_event_listener_with_callback(event, closure.as_ref().unchecked_ref())
        .is_ok()
    {
        closure.forget();
    }
}

fn with_app(handler: impl FnOnce(&mut App)) {
    APP.with_borrow_mut(|state| {
        if let Some(app) = state {
            handler(app);
        }
    });
}

impl App {
    fn cancel_timer(&mut self) {
        if let Some(timer) = self.timer.take() {
            self.window.clear_timeout_with_handle(timer);
        }
    }

    fn set_status(&self, status: &str) {
        if let Some(node) = self.document.get_element_by_id("status") {
            node.set_text_content(Some(status));
        }
    }

    fn show(&self, id: &str, visible: bool) {
        if let Some(node) = self.document.get_element_by_id(id) {
            let _ = node.class_list().toggle_with_force("hidden", !visible);
        }
    }

    fn update_view(&self) {
        if self
            .document
            .get_element_by_id("shelves")
            .is_some_and(|node| !node.has_attribute("hidden"))
        {
            let search = !self.query.is_empty() || self.override_filter.is_some();
            self.show("shelves", !search);
            self.show("catalogue", search);
        }

        if let Some(heading) = self.document.get_element_by_id("results-heading")
            && let Some(title) = heading.get_attribute("data-browse-title")
        {
            let text = if self.query.is_empty() {
                &title
            } else {
                self.locale.text("Search results", "Výsledky hledání")
            };
            heading.set_text_content(Some(text));
        }

        let Ok(params) = UrlSearchParams::new() else {
            return;
        };
        if !self.query.is_empty() {
            params.set("q", &self.query);
        }
        if let Some(filter) = &self.override_filter {
            params.set("filter", filter);
        }
        let query = String::from(params.to_string());
        let search = if query.is_empty() {
            String::new()
        } else {
            format!("?{query}")
        };
        if let Ok(path) = self.window.location().pathname()
            && let Ok(history) = self.window.history()
        {
            let fragment = self.window.location().hash().unwrap_or_default();
            let url = format!("{path}{search}{fragment}");
            let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&url));
        }
        if let Ok(links) = self.document.query_selector_all("[data-language]") {
            for index in 0..links.length() {
                if let Some(link) = links
                    .item(index)
                    .and_then(|node| node.dyn_into::<Element>().ok())
                    && let Some(href) = link.get_attribute("href")
                {
                    let path = href.split('?').next().unwrap_or(&href);
                    let _ = link.set_attribute("href", &format!("{path}{search}"));
                }
            }
        }
    }

    fn apply(&mut self) {
        self.update_view();
        let Some(rows) = &self.rows else { return };
        let filter = if self.query.is_empty() {
            self.override_filter
                .as_deref()
                .or(self.manifest.filter.as_deref())
        } else {
            None
        };
        let query = search::Query {
            text: &self.query,
            filter,
            applications_only: true,
        };
        self.matched = if query.is_empty() {
            rows.browse(true)
        } else {
            search::search(rows, &query)
                .into_iter()
                .map(|hit| hit.row)
                .collect()
        };
        self.drawn = self.manifest.shown.max(1).min(self.matched.len());
        if let Some(list) = self.document.get_element_by_id("results") {
            list.set_inner_html(&self.render(rows, 0..self.drawn));
        }
        self.update_count();
    }

    fn render(&self, rows: &Rows, range: std::ops::Range<usize>) -> String {
        self.matched[range]
            .iter()
            .map(|&index| rows.items[index].card_html_at(&self.manifest.root))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn update_count(&self) {
        self.show("load-sentinel", self.drawn < self.matched.len());
        self.set_status(
            &self
                .locale
                .status(self.drawn, self.matched.len(), &self.query),
        );
    }

    fn load_next(&mut self) {
        let Some(rows) = &self.rows else { return };
        let end = (self.drawn + self.manifest.shown.max(1)).min(self.matched.len());
        if let Some(list) = self.document.get_element_by_id("results") {
            let _ = list.insert_adjacent_html("beforeend", &self.render(rows, self.drawn..end));
        }
        self.drawn = end;
        self.update_count();
    }

    fn fetch(&mut self) {
        if self.loading || self.rows.is_some() {
            return;
        }
        self.loading = true;
        self.show("retry", false);
        self.set_status(self.locale.text("Loading apps…", "Načítání aplikací…"));
        let response = self.window.fetch_with_str(&self.manifest.apps);
        spawn_local(async move {
            let result = load(response).await;
            with_app(|app| {
                app.loading = false;
                match result {
                    Ok(rows) => {
                        app.rows = Some(rows);
                        app.apply();
                    }
                    Err(error) => {
                        web_sys::console::warn_1(&error);
                        app.set_status(app.locale.text(
                            "Could not load the app catalogue.",
                            "Katalog aplikací se nepodařilo načíst.",
                        ));
                        app.show("retry", true);
                    }
                }
            });
        });
    }
}

async fn load(promise: js_sys::Promise) -> Result<Rows, JsValue> {
    let response: Response = JsFuture::from(promise).await?.dyn_into()?;
    if !response.ok() {
        return Err(JsValue::from_str("App catalogue request failed"));
    }
    let buffer = JsFuture::from(response.array_buffer()?).await?;
    let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
    let view =
        CatalogView::open(&bytes).map_err(|_| JsValue::from_str("Unreadable app catalogue"))?;
    Ok(Rows::from_view(&view))
}
