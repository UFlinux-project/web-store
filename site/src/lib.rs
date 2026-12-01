//! The browser module: the same list, redrawn.
//!
//! Everything the page can know before a script runs, it already knows: the
//! first rows are in the HTML, and where the catalogue is kept is in a
//! `<script type=application/json>` the build wrote. This module's whole job is
//! the part that cannot be static - reordering the list under a keystroke - and it
//! does it by loading the same binary the desktop loads and running the same rules
//! from `shared`.
//!
//! There is no virtual DOM and no diffing. A screen is forty rows; the module
//! renders them to one string and hands it to `innerHTML`, which is faster than
//! patching forty nodes and leaves the module with no state beyond the rows and
//! the query - which is the state a person can read in the address bar anyway.

use std::cell::RefCell;

use shared::index::Rows;
use shared::search;
use shared::thousands;
use ufstore_catalog::CatalogView;
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::Element;
use web_sys::HtmlElement;
use web_sys::HtmlInputElement;
use web_sys::Response;
use web_sys::UrlSearchParams;
use web_sys::Window;

/// What the build knows about this page, inline in it as JSON.
///
/// Every path in it is relative to the document that carries it, which is what
/// lets one build be served from a hostname nobody predicted: a preview
/// deployment on `*.pages.dev` and the real one on `store.uflinux.org` read the
/// same bytes and both work.
#[derive(serde::Deserialize)]
struct Manifest {
    /// `./` on a page at the site root, `../` on one in a subdirectory.
    root: String,
    /// The applications slice: what the default page may show.
    apps: String,
    /// The whole catalogue, fetched only when somebody asks for it.
    all: String,
    applications: usize,
    total: usize,
    /// Rows to draw at a time, and how many the HTML already had.
    shown: usize,
    /// Whether this page *is* the whole catalogue, in which case it arrived
    /// without rows and the fetch is not optional.
    all_page: bool,
    /// Whether this page's list is a grid of cards. The build drew cards into the HTML,
    /// so a search that redrew them as rows would change the shape of the page under a
    /// reader; the flag comes from the same place the HTML's class does.
    #[serde(default)]
    cards: bool,
    /// The filter this page was generated for, so a shared chip link opens
    /// filtered rather than unfiltered and then jumps.
    filter: Option<String>,
}

/// What the module keeps between keystrokes.
struct App {
    manifest: Manifest,
    /// The rows in play: the applications slice until somebody asks for more.
    rows: Option<Rows>,
    /// Whether the whole catalogue has been fetched, which is what decides
    /// whether a search is allowed to answer with a library.
    all_loaded: bool,
    /// What is in the box, so a chip click can re-run the search without reading
    /// the DOM again.
    term: String,
    filter: Option<String>,
    /// Rows currently matched, in the order to show them.
    matched: Vec<usize>,
    /// How many of `matched` are on screen.
    drawn: usize,
    window: Window,
    /// The debounce timer, so a second keystroke cancels the first's work.
    timer: std::cell::Cell<i32>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// How long to wait after the last keystroke, in milliseconds.
///
/// The store waits 200 ms because it rebuilds a tantivy query and touches disk;
/// this scans rows already in memory - the whole catalogue in about two
/// milliseconds - so the wait is what feels like lag rather than what feels like
/// waiting for a server.
const DEBOUNCE_MS: i32 = 120;

/// Runs when the module is loaded. `<script type=module>` is deferred, so the
/// document is parsed and every element the module wants exists.
///
/// Cannot fail, because there is always a worse outcome than throwing: a page whose
/// module could not start still shows the rows the build printed, and a thrown error
/// would be the only thing that said why the box did nothing.
#[wasm_bindgen(start)]
pub fn start() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    wire_events(&document);

    // A page with no list of rows has nothing for this module to draw. An
    // application page ships the module for one reason, the button that copies the
    // install command, and that is wired above; fetching the catalogue here would be
    // a request made for no reader.
    let Some(manifest) = read_manifest(&document) else {
        return;
    };
    if document.get_element_by_id("results").is_none() {
        return;
    }
    let path = if manifest.all_page {
        manifest.all.clone()
    } else {
        manifest.apps.clone()
    };
    let filter = url_filter().or(manifest.filter.clone());

    APP.set(Some(App {
        manifest,
        rows: None,
        all_loaded: false,
        term: String::new(),
        filter,
        matched: Vec::new(),
        drawn: 0,
        window: window.clone(),
        timer: std::cell::Cell::new(0),
    }));
    set_status(&waiting_line());
    wasm_bindgen_futures::spawn_local(fetch(path, false));
}

/// Reads the build's manifest out of the page, if this page has one.
fn read_manifest(document: &web_sys::Document) -> Option<Manifest> {
    let json = document.get_element_by_id("store-data")?.text_content()?;
    match serde_json::from_str(&json) {
        Ok(manifest) => Some(manifest),
        Err(error) => {
            // The rows on the page are real and every link on them works, so this
            // is worth a line in a console and nothing on the screen.
            web_sys::console::warn_1(&format!("store-data: {error}").into());
            None
        }
    }
}

/// Attaches one listener and keeps it alive.
///
/// Every listener in this module lives as long as the document, so `forget` is the
/// right thing to do with it; a listener that could unregister itself would only be
/// a listener that has to be re-registered, which is a bug with no upside here.
macro_rules! on {
    ($node:expr, $event:literal, $listener:expr) => {{
        let listener = $listener;
        let _ = $node.add_event_listener_with_callback($event, listener.as_ref().unchecked_ref());
        listener.forget();
    }};
}

/// Attaches every listener this page's elements need, and skips the ones it has no
/// element for: an application page has a copy button and nothing else, and the 404
/// page has nothing at all.
fn wire_events(document: &web_sys::Document) {
    if let Some(input) = document.get_element_by_id("query") {
        on!(
            input,
            "input",
            Closure::<dyn FnMut()>::new(|| {
                let typed = element_value("query");
                if typed != current_term() {
                    set_term(&typed);
                    schedule();
                }
            })
        );
    }

    if let Some(form) = document.get_element_by_id("search") {
        // Without JavaScript the form posts to the package browser, which is a real
        // answer to a real question. With it, the box has already answered.
        on!(
            form,
            "submit",
            Closure::<dyn FnMut(web_sys::Event)>::new(|event: web_sys::Event| {
                event.prevent_default();
                set_term(&element_value("query"));
                apply();
            })
        );
    }

    // Chips are links to generated pages, so they work before the module loads; the
    // module takes the click and re-filters in place instead of reloading.
    for chip in elements(document, ".chip") {
        let wanted = chip.get_attribute("data-filter");
        on!(
            chip,
            "click",
            Closure::<dyn FnMut(web_sys::MouseEvent)>::new(move |event: web_sys::MouseEvent| {
                event.prevent_default();
                set_filter(wanted.clone());
                mark_chip(&wanted);
                apply();
            })
        );
    }

    for id in ["more", "show-all"] {
        let Some(button) = document.get_element_by_id(id) else {
            continue;
        };
        on!(
            button,
            "click",
            Closure::<dyn FnMut(web_sys::MouseEvent)>::new(move |event: web_sys::MouseEvent| {
                event.prevent_default();
                if id == "more" {
                    draw_more();
                } else {
                    load_everything();
                }
            })
        );
    }

    for button in elements(document, ".copy") {
        let wanted = button.get_attribute("data-copy").unwrap_or_default();
        on!(
            button,
            "click",
            Closure::<dyn FnMut()>::new(move || {
                // `navigator.clipboard` exists only on a secure origin, so a plain http
                // preview writes nothing: the command is on the screen as text, which is
                // why the button is a convenience and not the only way to get it.
                if let Some(clipboard) =
                    web_sys::window().map(|window| window.navigator().clipboard())
                {
                    let _ = clipboard.write_text(&wanted);
                }
            })
        );
    }
}

/// Defers the work until the typing stops.
///
/// Two keystrokes in a row are one question, and the answer to the first is not
/// worth computing.
fn schedule() {
    APP.with(|state| {
        let borrow = state.borrow();
        let Some(app) = borrow.as_ref() else {
            return;
        };
        let callback = Closure::<dyn FnMut()>::new(apply);
        if let Ok(id) = app
            .window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                callback.as_ref().unchecked_ref(),
                DEBOUNCE_MS,
            )
        {
            callback.forget();
            let previous = app.timer.replace(id);
            if previous != 0 {
                app.window.clear_timeout_with_handle(previous);
            }
        }
    });
}

/// Runs the query, redraws the list, and says what it did.
fn apply() {
    if choose_rows().is_err() {
        return;
    }
    APP.with(|state| {
        let state = state.borrow();
        let Some(app) = state.as_ref() else {
            return;
        };
        let Some(rows) = app.rows.as_ref() else {
            set_status(&waiting_line());
            return;
        };
        let html = render(app, rows, 0..app.drawn.min(app.matched.len()));
        if let Some(list) = app.document().get_element_by_id("results") {
            // The grid is for applications. Once every package is on screen the list
            // becomes a list, and the page says so with its own shape.
            let grid = app.manifest.cards && !app.all_loaded;
            let _ = list.class_list().toggle_with_force("cards", grid);
            let _ = list.class_list().toggle_with_force("rows", !grid);
            list.set_inner_html(&html);
        }
        // A shelf answers "what should I look at". A person who has typed has answered
        // that themselves, and the shelves would only push the results down the screen.
        toggle(&app.document(), "shelves", !is_searched(app));
        set_status(&status_line(app));
        toggle(&app.document(), "more", app.matched.len() > app.drawn);
        toggle(&app.document(), "show-all", !app.all_loaded);
        update_url(app);
    });
}

/// Whether the list on screen is an answer to something, rather than the list itself.
fn is_searched(app: &App) -> bool {
    !app.term.is_empty() || app.filter.is_some()
}

/// Decides which rows to show and how many, without touching the DOM.
fn choose_rows() -> Result<(), JsValue> {
    APP.with(|state| {
        let mut state = state.borrow_mut();
        let app = state.as_mut().ok_or("no app")?;
        let rows = app.rows.as_ref().ok_or("no rows")?;
        let query = search::Query {
            text: &app.term,
            filter: app.filter.as_deref(),
            // Applications only until the whole catalogue has been fetched: the
            // page a person got is the page a person searched.
            applications_only: !app.all_loaded,
        };
        app.matched = if query.is_empty() {
            rows.browse(!app.all_loaded)
        } else {
            search::search(rows, &query)
                .into_iter()
                .map(|hit| hit.row)
                .collect()
        };
        app.drawn = app.manifest.shown.max(1);
        Ok(())
    })
}

/// Renders rows `[from, to)` of the matched set as list items.
///
/// Cards while the list is applications, rows once a person has asked for every package:
/// a card is a promise about a program a person might choose, and `apk:main`'s four
/// thousand shared libraries are not choices, they are what the choices are made of.
fn render(app: &App, rows: &Rows, range: std::ops::Range<usize>) -> String {
    app.matched
        .iter()
        .skip(range.start)
        .take(range.end.saturating_sub(range.start))
        .map(|index| {
            let row = &rows.items[*index];
            if app.manifest.cards && !app.all_loaded {
                row.card_html()
            } else {
                row.html()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Appends the next screen, rather than rewriting the ones already read: a person
/// halfway down a list should not find themselves back at the top.
fn draw_more() {
    APP.with(|state| {
        let mut state = state.borrow_mut();
        let Some(app) = state.as_mut() else {
            return;
        };
        let end = (app.drawn + app.manifest.shown).min(app.matched.len());
        let html = match app.rows.as_ref() {
            Some(rows) => render(app, rows, app.drawn..end),
            None => String::new(),
        };
        if let Some(list) = app.document().get_element_by_id("results") {
            let _ = list.insert_adjacent_html("beforeend", &html);
        }
        app.drawn = end;
        let document = app.document();
        toggle(&document, "more", app.drawn < app.matched.len());
        set_status(&status_line(app));
    })
}

/// Fetches the whole catalogue, once, and makes it the list.
fn load_everything() {
    let path = APP.with(|state| {
        state
            .borrow()
            .as_ref()
            .map(|app| app.manifest.all.clone())
            .unwrap_or_default()
    });
    set_status(&format!(
        "Loading every package - {} of them - please wait.",
        thousands(total_count())
    ));
    wasm_bindgen_futures::spawn_local(fetch(path, true));
}

/// One GET, awaited as bytes, projected into rows, then drawn.
async fn fetch(path: String, everything: bool) {
    let promise = match web_sys::window() {
        Some(window) => window.fetch_with_str(&path),
        None => return,
    };
    match load(promise).await {
        Ok(rows) => {
            APP.with(|state| {
                if let Some(app) = state.borrow_mut().as_mut() {
                    app.rows = Some(rows);
                    app.all_loaded |= everything;
                }
            });
            apply();
        }
        Err(error) => set_status(&format!(
            "The catalogue would not load ({error:?}). The rows above are still real, \
             and every link on them works."
        )),
    }
}

/// One GET, awaited as bytes, projected into rows.
async fn load(promise: js_sys::Promise) -> Result<Rows, JsValue> {
    let response = JsFuture::from(promise).await?;
    let body: Response = response.dyn_into()?;
    if !body.ok() {
        return Err(JsValue::from_str("not here"));
    }
    let buffer = JsFuture::from(body.array_buffer()?).await?;
    let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
    let view = CatalogView::open(&bytes).map_err(|_| JsValue::from_str("unreadable catalogue"))?;
    Ok(Rows::from_view(&view))
}

/// The status line: how much of what, and of what.
///
/// Worded so that each state is true. An unfiltered list says how much of it is
/// visible, because "248 results" for the whole list reads as though something had
/// been searched; a search says how many matched, and says so when nothing did
/// rather than showing an empty box.
fn status_line(app: &App) -> String {
    let subject = if app.all_loaded {
        "packages"
    } else {
        "applications"
    };
    let matched = app.matched.len();
    let drawn = app.drawn.min(matched);
    let searched = is_searched(app);
    if !searched {
        if drawn >= matched {
            format!("All {matched} {subject}.")
        } else {
            format!("Showing {drawn} of {matched} {subject}.")
        }
    } else if matched == 0 {
        match &app.term {
            term if term.is_empty() => "Nothing is filed under this heading.".to_string(),
            term => format!("Nothing matches “{term}”."),
        }
    } else if drawn >= matched {
        format!(
            "{matched} {}.",
            if matched == 1 { "result" } else { "results" }
        )
    } else {
        format!("Showing {drawn} of {matched} results.")
    }
}

/// What the page is waiting for, before the data arrives.
fn waiting_line() -> String {
    APP.with(|state| {
        state
            .borrow()
            .as_ref()
            .map(|app| {
                let (count, subject) = if app.manifest.all_page {
                    (app.manifest.total, "packages")
                } else {
                    (app.manifest.applications, "applications")
                };
                format!("Loading {} {subject}.", thousands(count))
            })
            .unwrap_or_default()
    })
}

/// The number of packages, for a message written before the data has arrived.
fn total_count() -> usize {
    APP.with(|state| {
        state
            .borrow()
            .as_ref()
            .map(|app| app.manifest.total)
            .unwrap_or(0)
    })
}

/// The filter the page was opened with, so a pasted `?filter=source%3Aapk%3Amain`
/// opens filtered.
fn url_filter() -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    let params = UrlSearchParams::new_with_str(&search).ok()?;
    params.get("filter").filter(|value| !value.is_empty())
}

/// Rewrites `?q=&filter=` without adding a history entry.
///
/// A person who searches and then presses Back expects to leave the store, not to
/// walk backwards through their own typing. The query is still in the URL, so a
/// search can be copied to somebody else.
fn update_url(app: &App) {
    let Ok(params) = UrlSearchParams::new() else {
        return;
    };
    params.delete("q");
    params.delete("filter");
    if !app.term.is_empty() {
        params.set("q", &app.term);
    }
    if let Some(filter) = &app.filter {
        params.set("filter", filter);
    }
    let query = String::from(params.to_string());
    let target = if query.is_empty() {
        app.manifest.root.clone()
    } else {
        format!("{}?{query}", app.manifest.root)
    };
    if let Ok(history) = app.window.history() {
        let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&target));
    }
}

impl App {
    fn document(&self) -> web_sys::Document {
        self.window.document().expect("a document")
    }
}

/// The value of an input by id, or the empty string when there is no such input.
fn element_value(id: &str) -> String {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id(id))
        .and_then(|node| node.dyn_into::<HtmlInputElement>().ok())
        .map(|input| input.value())
        .unwrap_or_default()
}

/// The term the module believes is in the box.
fn current_term() -> String {
    APP.with(|state| {
        state
            .borrow()
            .as_ref()
            .map(|app| app.term.clone())
            .unwrap_or_default()
    })
}

/// Copies the box into the state, which is what the query is run from.
fn set_term(text: &str) {
    APP.with(|state| {
        if let Some(app) = state.borrow_mut().as_mut() {
            app.term = text.to_string();
        }
    });
}

fn set_filter(wanted: Option<String>) {
    APP.with(|state| {
        if let Some(app) = state.borrow_mut().as_mut() {
            app.filter = wanted;
        }
    });
}

fn set_status(text: &str) {
    if let Some(node) = element("status") {
        node.set_text_content(Some(text));
    }
}

fn toggle(document: &web_sys::Document, id: &str, visible: bool) {
    if let Some(node) = document.get_element_by_id(id) {
        let _ = node.class_list().toggle_with_force("hidden", !visible);
    }
}

/// Marks the chip whose filter is in force, and unmarks the rest, so the page the
/// module redrew says which of its own links it is showing.
fn mark_chip(wanted: &Option<String>) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    for chip in elements(&document, ".chip") {
        let chosen = &chip.get_attribute("data-filter") == wanted;
        let _ = chip.class_list().toggle_with_force("chosen", chosen);
        if chosen {
            let _ = chip.set_attribute("aria-current", "true");
        } else {
            let _ = chip.remove_attribute("aria-current");
        }
    }
}

fn element(id: &str) -> Option<Element> {
    web_sys::window()?.document()?.get_element_by_id(id)
}

/// Every element matching a selector, as HTML elements.
fn nodes(document: &web_sys::Document, selector: &str) -> Vec<web_sys::Node> {
    document
        .query_selector_all(selector)
        .map(|list| {
            (0..list.length())
                .filter_map(|index| list.item(index))
                .collect()
        })
        .unwrap_or_default()
}

fn elements(document: &web_sys::Document, selector: &str) -> Vec<HtmlElement> {
    nodes(document, selector)
        .into_iter()
        .filter_map(|node| node.dyn_into::<HtmlElement>().ok())
        .collect()
}
