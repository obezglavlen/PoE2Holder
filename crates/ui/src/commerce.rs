//! Shared commerce kit (port of the result/listing/league parts of `UI/ItemComponents.swift`
//! and a minimal SVG port of `UI/PriceHistoryView.swift`).

use dioxus::prelude::*;
use poe2holder_core::{ParsedItem, Rarity};

use crate::backend::{
    BackendHandle, FetchedListing, ListingInfoExt, Poe2ScoutPricePoint, PriceSummary, PricedResult,
    PricedResultExt, QueryMode,
};
use crate::controls::{sleep_ms, ButtonKind, PoButton, PoSelect};
use crate::icons::{Icon, Icons};
use crate::item_card::{
    extra_mods_group, sort_direction_icon, ItemCard, ItemCardData, ItemCardSort,
};
use crate::item_kit::{format_price, PoErrorBanner};
use crate::primitives::{PoPlaque, SectionRule};
use crate::trade_query_editor::{extra_listing_mods, SortDirection};

/// Menu picker for the trade league, always including the current selection (`LeaguePicker`).
#[component]
pub fn LeaguePicker(
    league: String,
    leagues: Vec<String>,
    on_select: EventHandler<String>,
    #[props(default = true)] show_label: bool,
) -> Element {
    let mut options = leagues;
    if !options.contains(&league) {
        options.insert(0, league.clone());
    }
    if options.is_empty() {
        options.push(league.clone());
    }
    rsx! {
        div { class: "league-picker",
            if show_label {
                span { class: "field-label", "League" }
            }
            PoSelect {
                options,
                value: league,
                onchange: on_select,
                aria_label: "League".to_string(),
                class: "league-picker__select".to_string(),
            }
        }
    }
}

/// Adaptive price formatting for history axis labels and caption (`formatHistoryPrice`).
pub fn format_history_price(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    let abs = value.abs();
    if abs == 0.0 {
        return "0".to_string();
    }
    if abs >= 1000.0 {
        return format!("{value:.0}");
    }
    if abs >= 1.0 {
        return format!("{value:.2}");
    }
    if abs >= 0.01 {
        return trim_trailing_zeros(format!("{value:.4}"));
    }
    let exponent = abs.log10().floor();
    let decimals = (-exponent) as i32 + 2;
    if decimals <= 8 {
        let text = trim_trailing_zeros(format!("{value:.prec$}", prec = decimals.max(0) as usize));
        if text != "0" && text != "-0" {
            return text;
        }
    }
    format!("{value:.2e}")
}

fn trim_trailing_zeros(text: String) -> String {
    if !text.contains('.') {
        return text;
    }
    let mut result = text;
    while result.ends_with('0') {
        result.pop();
    }
    if result.ends_with('.') {
        result.pop();
    }
    result
}

/// Caption for the chart; omits the period change when there is only one point
/// (`formatHistoryCaption`).
pub fn format_history_caption(points: &[Poe2ScoutPricePoint], currency_name: &str) -> Option<String> {
    let latest = points.last()?;
    let mut text = format!(
        "Latest {} {}",
        format_history_price(latest.price),
        currency_name
    );
    if points.len() > 1 {
        let first = &points[0];
        if first.price > 0.0 {
            let change = (latest.price - first.price) / first.price * 100.0;
            text.push_str(&format!(" · {change:+.1}%"));
        }
    }
    Some(text)
}

fn month_abbrev(month: &str) -> &str {
    match month {
        "01" => "Jan",
        "02" => "Feb",
        "03" => "Mar",
        "04" => "Apr",
        "05" => "May",
        "06" => "Jun",
        "07" => "Jul",
        "08" => "Aug",
        "09" => "Sep",
        "10" => "Oct",
        "11" => "Nov",
        "12" => "Dec",
        other => other,
    }
}

/// Civil date/time (UTC) from Unix epoch seconds (Howard Hinnant's `civil_from_days`).
fn epoch_parts(seconds: f64) -> (i64, u32, u32, u32, u32) {
    let total = seconds.floor() as i64;
    let days = total.div_euclid(86_400);
    let secs_of_day = total.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    let hour = (secs_of_day / 3_600) as u32;
    let minute = ((secs_of_day % 3_600) / 60) as u32;
    (year, month as u32, day as u32, hour, minute)
}

/// Axis label for a Unix epoch timestamp: time when all points are on one day, else "Mon d".
fn iso_date_label(time: f64, same_day: bool) -> String {
    let (_, month, day, hour, minute) = epoch_parts(time);
    if same_day {
        format!("{hour:02}:{minute:02}")
    } else {
        let month = format!("{month:02}");
        format!("{} {day}", month_abbrev(&month))
    }
}

/// Catmull-Rom spline → cubic Bézier SVG path.
fn catmull_rom_path(points: &[(f64, f64)]) -> String {
    let Some(first) = points.first() else {
        return String::new();
    };
    let mut d = format!("M{:.2} {:.2}", first.0, first.1);
    for i in 0..points.len().saturating_sub(1) {
        let p0 = if i == 0 { points[0] } else { points[i - 1] };
        let p1 = points[i];
        let p2 = points[i + 1];
        let p3 = if i + 2 < points.len() {
            points[i + 2]
        } else {
            p2
        };
        let c1 = (p1.0 + (p2.0 - p0.0) / 6.0, p1.1 + (p2.1 - p0.1) / 6.0);
        let c2 = (p2.0 - (p3.0 - p1.0) / 6.0, p2.1 - (p3.1 - p1.1) / 6.0);
        d.push_str(&format!(
            " C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
            c1.0, c1.1, c2.0, c2.1, p2.0, p2.1
        ));
    }
    d
}

/// Poe2Scout price-history chart as a hand-built inline SVG (`PriceHistoryView`).
#[component]
pub fn PriceHistoryView(
    #[props(default)] points: Vec<Poe2ScoutPricePoint>,
    #[props(default)] currency_name: String,
    #[props(default)] compact: bool,
) -> Element {
    let compact_class = if compact { "price-history--compact" } else { "" };
    if points.is_empty() {
        return rsx! {
            div { class: "price-history {compact_class}",
                SectionRule { title: "Price history" }
                span { class: "price-history__empty", "No price history yet" }
            }
        };
    }

    const W: f64 = 320.0;
    let h = if compact { 96.0 } else { 128.0 };
    let pad_l = 24.0;
    let pad_r = 52.0;
    let pad_t = 8.0;
    let pad_b = 20.0;
    let plot_w = W - pad_l - pad_r;
    let plot_h = h - pad_t - pad_b;
    let bottom_y = pad_t + plot_h;

    let mut min_price = f64::INFINITY;
    let mut max_price = f64::NEG_INFINITY;
    for p in &points {
        min_price = min_price.min(p.price);
        max_price = max_price.max(p.price);
    }
    if max_price <= min_price {
        let delta = if max_price.abs() < 1e-9 {
            1.0
        } else {
            max_price.abs() * 0.1
        };
        min_price -= delta;
        max_price += delta;
    }
    let n = points.len();
    let coords: Vec<(f64, f64)> = points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let x = if n == 1 {
                pad_l + plot_w / 2.0
            } else {
                pad_l + plot_w * i as f64 / (n - 1) as f64
            };
            let y = pad_t + plot_h * (1.0 - (p.price - min_price) / (max_price - min_price));
            (x, y)
        })
        .collect();
    let line_path = catmull_rom_path(&coords);
    let area_path = if n > 1 {
        let first = coords[0];
        let last = coords[n - 1];
        format!(
            "{line_path} L{:.2} {:.2} L{:.2} {:.2} Z",
            last.0, bottom_y, first.0, bottom_y
        )
    } else {
        String::new()
    };

    // 3 grid rows / columns (Swift `.automatic(desiredCount: 3)`).
    let y_grid: Vec<(f64, f64, String)> = (0..3)
        .map(|step| {
            let pct = step as f64 / 2.0;
            let y = pad_t + plot_h * pct;
            let price = max_price - (max_price - min_price) * pct;
            (y, price, format_history_price(price))
        })
        .collect();
    let same_day = {
        let day = |time: f64| (time.floor() as i64).div_euclid(86_400);
        day(points[0].time) == day(points[n - 1].time)
    };
    let mut x_indices = vec![0, n / 2, n - 1];
    x_indices.dedup();
    let x_grid: Vec<(f64, String)> = x_indices
        .iter()
        .map(|&index| {
            let x = if n == 1 {
                pad_l + plot_w / 2.0
            } else {
                pad_l + plot_w * index as f64 / (n - 1) as f64
            };
            (x, iso_date_label(points[index].time, same_day))
        })
        .collect();

    let caption = format_history_caption(&points, &currency_name).unwrap_or_default();
    let svg_h = format!("{h}");

    rsx! {
        div { class: "price-history {compact_class}",
            SectionRule { title: "Price history" }
            div { class: "po-well price-history__chart",
                svg {
                    class: "price-history__svg",
                    view_box: "0 0 320 {svg_h}",
                    role: "img",
                    "aria-label": "Price history chart",
                    for (y, _, label) in y_grid.iter() {
                        line {
                            class: "price-history__grid",
                            x1: "{pad_l}",
                            x2: "{pad_l + plot_w}",
                            y1: "{y}",
                            y2: "{y}",
                        }
                        text {
                            class: "price-history__label",
                            x: "{W - 2.0}",
                            y: "{y + 3.0}",
                            text_anchor: "end",
                            "{label}"
                        }
                    }
                    for (x, label) in x_grid.iter() {
                        line {
                            class: "price-history__grid",
                            x1: "{x}",
                            x2: "{x}",
                            y1: "{pad_t}",
                            y2: "{bottom_y}",
                        }
                        text {
                            class: "price-history__label",
                            x: "{x}",
                            y: "{h - 4.0}",
                            text_anchor: "middle",
                            "{label}"
                        }
                    }
                    if !area_path.is_empty() {
                        path { d: "{area_path}", fill: "var(--accent)", fill_opacity: "0.08", stroke: "none" }
                    }
                    if !line_path.is_empty() && n > 1 {
                        path { class: "price-history__line", d: "{line_path}" }
                    }
                    if n == 1 {
                        circle {
                            cx: "{coords[0].0}",
                            cy: "{coords[0].1}",
                            r: "3",
                            fill: "var(--accent)",
                        }
                    }
                }
                if !caption.is_empty() {
                    span { class: "price-history__caption", "{caption}" }
                }
            }
        }
    }
}

/// One listing row with a one-click whisper copy for the seller message (`ListingRowView`).
#[component]
pub fn ListingRowView(
    result: PricedResult,
    #[props(default)] extra_mods: Vec<String>,
    #[props(default)] on_open_trade: Option<EventHandler<()>>,
    #[props(default)] trade_busy: bool,
    #[props(default)] on_copy_whisper: Option<EventHandler<String>>,
) -> Element {
    let mut copied = use_signal(|| false);
    let mut data = ItemCardData::from_fetched(&result.listing.item);
    data.mods = extra_mods_group(&extra_mods);
    let seller = result.listing.listing.seller().map(str::to_string);
    let display_price = result.listing.listing.display_price();
    let chaos = result.chaos_value;
    let whisper = result
        .whisper()
        .map(str::to_string)
        .filter(|w| !w.is_empty());
    let show_copy = whisper.is_some() && on_copy_whisper.is_some();
    let copy_click = {
        let whisper = whisper.clone();
        move |_| {
            let Some(whisper) = whisper.clone() else {
                return;
            };
            if let Some(cb) = on_copy_whisper {
                cb.call(whisper);
            }
            copied.set(true);
            spawn(async move {
                sleep_ms(1200).await;
                copied.set(false);
            });
        }
    };
    let is_copied = copied();
    let copy_class = if is_copied {
        "icon-btn icon-btn--copied"
    } else {
        "icon-btn"
    };
    rsx! {
        div { class: "listing-row",
            ItemCard {
                data,
                compact: true,
            }
            div { class: "listing-card__footer",
                div { class: "listing-card__commerce",
                    if let Some(seller) = seller {
                        span { class: "listing-card__seller", "{seller}" }
                    }
                    span { class: "listing-card__price", "{display_price}" }
                    if let Some(chaos) = chaos {
                        span { class: "listing-row__chaos", "{format_price(chaos)}c" }
                    }
                }
                div { class: "listing-card__actions",
                    if let Some(on_open_trade) = on_open_trade {
                        PoButton {
                            kind: ButtonKind::Secondary,
                            compact: true,
                            disabled: trade_busy,
                            aria_label: Some("Open this listing's exact search on pathofexile2.com".to_string()),
                            onclick: move |_| on_open_trade.call(()),
                            Icon { name: Icons::Safari, size: 16 }
                            "Trade"
                        }
                    }
                    if show_copy {
                        button {
                            r#type: "button",
                            class: "{copy_class}",
                            "aria-label": "Copy whisper",
                            title: if is_copied { "Whisper copied" } else { "Copy whisper" },
                            onclick: copy_click,
                            Icon { name: if is_copied { Icons::Checkmark } else { Icons::DocOnDoc }, size: 16 }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub enum PriceHistory {
    #[default]
    Hidden,
    Loading,
    Loaded {
        points: Vec<Poe2ScoutPricePoint>,
        currency_name: String,
    },
    Failed(String),
}

pub(crate) async fn load_price_history(
    backend: BackendHandle,
    item: ParsedItem,
    league: String,
    mut history: Signal<PriceHistory>,
    generation: Signal<u64>,
    request: u64,
) {
    if !matches!(item.rarity, Rarity::Unique | Rarity::Currency) {
        return;
    }
    history.set(PriceHistory::Loading);
    let currency = backend.0.app_state().await.price_history_currency;
    if generation() != request {
        return;
    }
    let result = backend.0.scout_price_history(&item, &league, &currency).await;
    if generation() != request {
        return;
    }
    let points = match result {
        Ok(points) => points,
        Err(message) => {
            history.set(PriceHistory::Failed(message));
            return;
        }
    };
    let currency_name = backend.0.scout_currencies(&league).await
        .into_iter()
        .find(|entry| entry.api_id.eq_ignore_ascii_case(&currency))
        .map(|entry| entry.text)
        .unwrap_or(currency);
    if generation() == request {
        history.set(PriceHistory::Loaded { points, currency_name });
    }
}

/// Gold price plaque, trade actions, ledger-style cheapest listings and the price-history
/// chart for a price summary (`PriceSummaryView`).
#[component]
pub fn PriceSummaryView(
    summary: PriceSummary,
    #[props(default)] compact: bool,
    #[props(default)] history: PriceHistory,
    on_open_trade: EventHandler<(String, Option<String>)>,
    #[props(default)] on_add_to_live_search: Option<EventHandler<()>>,
    #[props(default)] on_copy_whisper: Option<EventHandler<String>>,
) -> Element {
    let compact_class = if compact { "price-summary--compact" } else { "" };
    let headline: Option<(String, String, String)> = if let Some(median) = summary.median_price {
        Some((
            "Median price".to_string(),
            format_price(median),
            summary.currency_label.to_lowercase(),
        ))
    } else {
        summary.results.iter().find_map(|result| {
            let price = result.listing.listing.price.as_ref()?;
            let amount = price.amount?;
            let currency = price.currency.as_deref()?;
            Some((
                "Cheapest".to_string(),
                format_price(amount),
                currency.to_lowercase(),
            ))
        })
    };
    let range_text: Option<String> = match (summary.min_price, summary.max_price) {
        (Some(min), Some(max)) => Some(format!("{} – {}", format_price(min), format_price(max))),
        _ => None,
    };
    let league = summary.league.clone();
    let search_id = summary.search_id.clone();
    let trade_click = move |_| on_open_trade.call((league.clone(), search_id.clone()));
    let visible_results = summary
        .results
        .iter()
        .take(if compact { 5 } else { 10 })
        .cloned()
        .collect::<Vec<_>>();
    let empty_text = if summary.total_listings == 0 {
        "No listings found"
    } else {
        "No priced listings"
    };
    let show_relaxed = summary.query_mode == QueryMode::Relaxed;
    let show_low_sample = summary.total_listings > 0 && summary.total_listings < 3;
    let total_listings = summary.total_listings;
    let matched_mods = summary.matched_mods;

    rsx! {
        div { class: "price-summary {compact_class}",
            PoPlaque { compact,
                div { class: "price-headline",
                    if let Some((label, number, unit)) = headline {
                        span { class: "price-headline__label", "{label}" }
                        div { class: "price-headline__value",
                            span { class: "price-headline__number", "{number}" }
                            if !unit.is_empty() {
                                span { class: "price-headline__unit", "{unit}" }
                            }
                        }
                    } else {
                        span { class: "price-headline__empty", "{empty_text}" }
                    }
                    div { class: "price-summary__meta",
                        if let Some(range) = range_text {
                            span { "{range}" }
                            span { "·" }
                        }
                        span { "{total_listings} listings" }
                        if matched_mods > 0 {
                            span { "·" }
                            span { "{matched_mods} mods" }
                        }
                        if show_relaxed {
                            span { "·" }
                            span { class: "text-warning", "Relaxed" }
                        }
                        if show_low_sample {
                            span { "·" }
                            span { class: "text-warning", "Low sample" }
                        }
                    }
                }
            }
            if summary.failed_fetch_batches > 0 {
                span { class: "text-warning", role: "status",
                    "Some listings failed to load. Select Search trade to try again."
                }
            }
            if !summary.unmatched.is_empty() {
                div { class: "text-warning", role: "status",
                    "No trade stat found for these modifiers"
                    ul {
                        for (index, modifier) in summary.unmatched.iter().enumerate() {
                            li { key: "{index}", "{modifier.text}" }
                        }
                    }
                }
            }
            if !summary.omitted_trade_filters.is_empty() {
                div { class: "text-warning", role: "status",
                    "Trade limit reached. Prices may differ for these omitted filters."
                    ul {
                        for (index, name) in summary.omitted_trade_filters.iter().enumerate() {
                            li { key: "{index}", "{name}" }
                        }
                    }
                }
            }
            div { class: "price-summary__actions",
                PoButton {
                    kind: ButtonKind::Secondary,
                    onclick: trade_click,
                    Icon { name: Icons::Safari, size: 16 }
                    "Open in Trade"
                }
                if let Some(on_add) = on_add_to_live_search {
                    PoButton {
                        kind: ButtonKind::Secondary,
                        compact: true,
                        aria_label: Some("Add to the Live search tab".to_string()),
                        onclick: move |_| on_add.call(()),
                        Icon { name: Icons::RadioWaves, size: 16 }
                        "Live search"
                    }
                }
            }
            if !visible_results.is_empty() {
                span { class: "listings-heading", "Cheapest listings" }
                div { class: "po-well listings-well",
                    for result in visible_results {
                        ListingRowView {
                            key: "{result.listing.id}",
                            extra_mods: extra_listing_mods(&result.listing.item, &summary.matched),
                            result,
                            on_copy_whisper: on_copy_whisper,
                        }
                    }
                }
            }
            match history {
                PriceHistory::Hidden => rsx! {},
                PriceHistory::Loading => rsx! {
                    span { class: "price-history__empty", role: "status", "Loading price history…" }
                },
                PriceHistory::Loaded { points, currency_name } => rsx! {
                    PriceHistoryView { points, currency_name, compact }
                },
                PriceHistory::Failed(message) => rsx! {
                    SectionRule { title: "Price history" }
                    PoErrorBanner { message }
                },
            }
        }
    }
}

/// Full listing card shared by Trade tab results and Live Search new listings: universal item
/// card and Copy Whisper / Trade actions (`TradeListingCard`).
#[component]
pub fn TradeListingCard(
    listing: FetchedListing,
    #[props(default)] sort: Option<ItemCardSort>,
    #[props(default)] on_open_trade: Option<EventHandler<()>>,
    #[props(default)] trade_busy: bool,
    #[props(default)] on_copy_whisper: Option<EventHandler<String>>,
) -> Element {
    let data = ItemCardData::from_fetched(&listing.item);
    let seller = listing.listing.seller().map(str::to_string);
    let price = listing.listing.display_price();
    let whisper = listing.listing.whisper.clone().filter(|w| !w.is_empty());
    let copy_click = {
        let whisper = whisper.clone();
        move |_| {
            if let (Some(whisper), Some(cb)) = (whisper.clone(), on_copy_whisper) {
                cb.call(whisper);
            }
        }
    };
    let show_copy = whisper.is_some() && on_copy_whisper.is_some();
    let price_node: Element = match &sort {
        Some(sort) => {
            let direction = match sort.active.as_ref() {
                Some(active) if active.key == "price" => Some(active.direction),
                Some(_) => None,
                // Default normal request sorts by price asc.
                None => Some(SortDirection::Asc),
            };
            let on_sort = sort.on_sort;
            rsx! {
                button {
                    r#type: "button",
                    class: "listing-card__price listing-card__price--sortable",
                    onclick: move |_| on_sort.call("price".to_string()),
                    "{price}"
                    if let Some(direction) = direction {
                        Icon {
                            name: sort_direction_icon(direction),
                            size: 16,
                            class: "item-card__sort-icon".to_string(),
                        }
                    }
                }
            }
        }
        None => rsx! {
            span { class: "listing-card__price", "{price}" }
        },
    };
    rsx! {
        div { class: "po-panel listing-card",
            ItemCard { data, sort: sort.clone() }
            div { class: "listing-card__footer",
                div { class: "listing-card__commerce",
                    if let Some(seller) = seller {
                        span { class: "listing-card__seller", "{seller}" }
                    }
                    {price_node}
                }
                div { class: "listing-card__actions",
                    if show_copy {
                        PoButton {
                            kind: ButtonKind::Secondary,
                            compact: true,
                            onclick: copy_click,
                            "Copy Whisper"
                        }
                    }
                    if let Some(on_open_trade) = on_open_trade {
                        PoButton {
                            kind: ButtonKind::Secondary,
                            compact: true,
                            disabled: trade_busy,
                            aria_label: Some("Open this listing's search on pathofexile2.com".to_string()),
                            onclick: move |_| on_open_trade.call(()),
                            Icon { name: Icons::Safari, size: 16 }
                            "Trade"
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_formatting_matches_swift_cases() {
        assert_eq!(format_history_price(0.0), "0");
        assert_eq!(format_history_price(1.5), "1.50");
        assert_eq!(format_history_price(1234.5), "1234");
        assert_eq!(format_history_price(0.1234), "0.1234");
        // floor(log10(0.000123)) = -4 → 6 decimals → "0.000123"
        assert_eq!(format_history_price(0.000123), "0.000123");
        assert_eq!(format_history_price(f64::NAN), "0");
    }

    #[test]
    fn history_caption_omits_change_for_single_point() {
        let point = |price: f64, day: u32| Poe2ScoutPricePoint {
            time: 1_797_508_800.0 + (day as f64 - 17.0) * 86_400.0,
            price,
            quantity: None,
        };
        let single = [point(2.0, 22)];
        assert_eq!(
            format_history_caption(&single, "Divine Orb").as_deref(),
            Some("Latest 2.00 Divine Orb")
        );
        let pair = [point(2.0, 21), point(3.0, 22)];
        assert_eq!(
            format_history_caption(&pair, "Divine Orb").as_deref(),
            Some("Latest 3.00 Divine Orb · +50.0%")
        );
        assert!(format_history_caption(&[], "Divine Orb").is_none());
    }

    #[test]
    fn catmull_rom_path_has_cubic_segments() {
        assert_eq!(catmull_rom_path(&[]), "");
        assert_eq!(catmull_rom_path(&[(1.0, 2.0)]), "M1.00 2.00");
        let path = catmull_rom_path(&[(0.0, 0.0), (10.0, 10.0), (20.0, 0.0)]);
        assert_eq!(path.matches('C').count(), 2);
        assert!(path.starts_with("M0.00 0.00 C"));
    }

    #[test]
    fn date_label_switches_between_time_and_day() {
        // 2026-12-22T14:30:00Z = 1797949800, 2026-01-05T09:00:00Z = 1767603600
        assert_eq!(iso_date_label(1_797_949_800.0, true), "14:30");
        assert_eq!(iso_date_label(1_797_949_800.0, false), "Dec 22");
        assert_eq!(iso_date_label(1_767_603_600.0, false), "Jan 5");
    }
}
