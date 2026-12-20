use actix_web::{web, App, HttpServer, Responder, HttpResponse, HttpRequest};
use crate::fetch_contribution_stats;
use crate::config::Config;
use std::sync::Mutex;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};
use lazy_static::lazy_static;
use serde::{Serialize, Deserialize};
use askama::Template;
use crate::color;
use crate::templates::{ContributionStatsTemplate, ContributionSvgGraphTemplate, ContributionGraphHtmlTemplate, GraphCell, GraphView};
use log::{info, error};

lazy_static! {
    static ref MEMORY_CACHE: Mutex<HashMap<String, (crate::ContributionStats, u64)>> = Mutex::new(HashMap::new());
}

#[derive(Serialize, Deserialize)]
struct FileCache(HashMap<String, (crate::ContributionStats, u64)>);

fn prepare_graph_template_data<'a>(
    stats: &'a crate::ContributionStats,
    params: &HashMap<String, String>,
    config: &Config
) -> ContributionSvgGraphTemplate<'a> {
    let primary_color = params.get("primary-color").cloned().unwrap_or_else(|| config.default_fg.clone());
    let bg_color = params.get("background-color").cloned().unwrap_or_else(|| config.default_bg.clone());
    let svg_height = params.get("svg-height").cloned().unwrap_or_else(|| config.default_svg_height.clone());
    let show_months = params.get("show-months").and_then(|v| v.parse::<bool>().ok()).unwrap_or(config.default_show_months);
    let show_weekdays = params.get("show-weekdays").and_then(|v| v.parse::<bool>().ok()).unwrap_or(config.default_show_weekdays);
    let transition_hue = params.get("transition-hue").and_then(|v| v.parse::<bool>().ok()).unwrap_or(config.default_transition_hue);
    let font_size = params.get("font-size").cloned().unwrap_or_else(|| config.default_font_size.clone());

    let max_count = stats.daily_contributions.iter().map(|(_, c, _, _)| *c).max().unwrap_or(0);
    let max_rows = 7;
    let color_shades: Vec<String> = match params.get("palette").map(|p| p.as_str()) {
        // GitHub's native dark-mode contribution palette
        Some("github-dark") => ["#161b22", "#0e4429", "#006d32", "#26a641", "var(--gh-l4)"]
            .iter()
            .map(|s| s.to_string())
            .collect(),
        // Adapt to the Glance theme (dark or light) via its CSS variables
        Some("auto") => vec![
            "var(--color-widget-background-highlight)".to_string(),
            "color-mix(in srgb, var(--gh-l4) 25%, var(--color-widget-background))".to_string(),
            "color-mix(in srgb, var(--gh-l4) 45%, var(--color-widget-background))".to_string(),
            "color-mix(in srgb, var(--gh-l4) 70%, var(--color-widget-background))".to_string(),
            "var(--gh-l4)".to_string(),
        ],
        _ => color::derive_color_shades_with_bg(&primary_color, &bg_color, transition_hue),
    };
    let cells: Vec<GraphCell> = stats.daily_contributions.iter().enumerate().map(|(i, (date, count, label, level))| {
        let col = i / max_rows;
        let row = i % max_rows;
        let color = color_shades
            .get(*level as usize)
            .cloned()
            .unwrap_or_else(|| color_shades[0].clone());
        let hover_text = if !label.is_empty() { label.clone() } else { format!("{}: {} contributions", date, count) };
        GraphCell {
            date: date.clone(),
            count: *count,
            col,
            row,
            color,
            hover_text,
        }
    }).collect();
    let mut month_labels = Vec::new();
    let mut last_month = String::new();
    for (i, (date, _, _, _)) in stats.daily_contributions.iter().enumerate() {
        if let Ok(ndate) = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d") {
            let month = ndate.format("%b").to_string();
            if month != last_month {
                let col = i / max_rows;
                // 月份标签至少间隔 3 列,避免相邻月份文字重叠
                if month_labels.last().map(|(c, _): &(usize, String)| col >= c + 3).unwrap_or(true) {
                    month_labels.push((col, month.clone()));
                }
                last_month = month;
            }
        }
    }
    let cell_size = 11usize;
    let cell_gap = 3usize;
    let n_cols = if stats.daily_contributions.is_empty() { 0 } else { cells.len().div_ceil(max_rows) };
    let label_offset = if show_weekdays { 30 } else { 5 };
    let view_box_right = label_offset + n_cols * (cell_size + cell_gap);
    let top_offset = if show_months { 20 } else { 5 };
    let view_box_bottom = top_offset + max_rows * (cell_size + cell_gap) + 5;
    let total_font_size = font_size
        .parse::<f32>()
        .map(|f| (f + 1.0).to_string())
        .unwrap_or_else(|_| font_size.clone());
    ContributionSvgGraphTemplate{
        stats,
        max_count,
        cells,
        show_months,
        show_weekdays,
        primary_color,
        color_shades,
        month_labels,
        weekday_labels: config.weekday_labels.clone(),
        svg_height,
        cell_radius: config.cell_radius,
        font_size,
        view_box_right,
        view_box_bottom,
        label_offset,
        top_offset,
        total_font_size,
    }
}

fn add_widget_headers(title: &str, title_url: Option<&String>, builder: &mut actix_web::HttpResponseBuilder) {
    builder.insert_header(("Widget-Title", title));
    if let Some(url) = title_url {
        if !url.is_empty() {
            builder.insert_header(("Widget-Title-URL", url.clone()));
        }
    }
    builder.insert_header(("Widget-Content-Type", "html"));
}

pub async fn run_api_server() -> std::io::Result<()> {
    let config = Config::from_env();

    info!("Starting API server on 0.0.0.0:8080");
    info!("Cache enabled: {}, type: {}, duration: {}s", config.cache_enabled, config.cache_type, config.cache_duration_secs);

    if config.cache_enabled && config.cache_type == "memory" {
        let config_clone = config.clone();
        tokio::spawn(async move {
            let interval = std::time::Duration::from_secs(60);
            loop {
                tokio::time::sleep(interval).await;
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
                let mut cache = MEMORY_CACHE.lock().unwrap();
                let before = cache.len();
                cache.retain(|_, &mut (_, timestamp)| now - timestamp < config_clone.cache_duration_secs);
                let after = cache.len();
                if before != after {
                    info!("Memory cache cleaned: {} -> {} entries", before, after);
                }
            }
        });
    }

    HttpServer::new(|| {
        App::new()
            .route("/stats/{username}", web::get().to(stats_handler))
            .route("/graph_svg/{username}", web::get().to(|path, req| svg_graph_handler(path, req)))
            .route("/graph/{username}", web::get().to(|path, req| graph_html_handler(path, req)))
    })
    .bind(std::env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string()))?
    .run()
    .await
}

async fn get_stats(username: &str) -> Result<crate::ContributionStats, String> {
    let config = Config::from_env();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();

    let stats = if config.cache_enabled {
        if config.cache_type == "memory" {
            if let Some(stats) = {
                let cache = MEMORY_CACHE.lock().unwrap();
                cache.get(username).cloned()
            } {
                if now - stats.1 < config.cache_duration_secs {
                    Some(stats.0)
                } else {
                    None
                }
            } else {
                None
            }
        } else if config.cache_type == "file" {
            if let Ok(mut file) = std::fs::File::open(&config.cache_file_path) {
                if let Ok(file_cache) = serde_json::from_reader::<_, FileCache>(&mut file) {
                    if let Some((stats, timestamp)) = file_cache.0.get(username) {
                        if now - *timestamp < config.cache_duration_secs {
                            Some(stats.clone())
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let stats = match stats {
        Some(stats) => stats,
        None => match fetch_contribution_stats(username, None).await {
            Ok(stats) => {
                if config.cache_enabled {
                    if config.cache_type == "memory" {
                        let mut cache = MEMORY_CACHE.lock().unwrap();
                        cache.insert(username.to_string(), (stats.clone(), now));
                    } else if config.cache_type == "file" {
                        let mut cache_map = if let Ok(mut file) = std::fs::File::open(&config.cache_file_path) {
                            if let Ok(file_cache) = serde_json::from_reader::<_, FileCache>(&mut file) {
                                file_cache.0
                            } else {
                                HashMap::new()
                            }
                        } else {
                            HashMap::new()
                        };
                        cache_map.insert(username.to_string(), (stats.clone(), now));
                        let file_cache = FileCache(cache_map);
                        if let Ok(mut file) = std::fs::File::create(&config.cache_file_path) {
                            let _ = serde_json::to_writer(&mut file, &file_cache);
                        }
                    }
                }
                stats
            },
            Err(e) => return Err(format!("Error: {}", e)),
        },
    };
    Ok(stats)
}

async fn stats_handler(path: web::Path<String>, req: HttpRequest) -> impl Responder {
    let username = path.into_inner();
    info!("Received /stats request for user: {}", username);
    let query = req.query_string();
    let params: HashMap<_, _> = url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
    let show_quartiles = params.get("show_quartiles").map(|v| v == "true").unwrap_or(true);
    match get_stats(&username).await {
        Ok(stats) => {
            info!("Successfully got stats for user: {}", username);
            let template = ContributionStatsTemplate { 
                stats: &stats,
                show_quartiles,
                quartiles_string: stats.quartiles.iter().map(|q| q.to_string()).collect::<Vec<_>>().join(" "),
            };
            match template.render() {
                Ok(body) => {
                    let mut builder = HttpResponse::Ok();
                    builder.content_type("text/html");
                    add_widget_headers("GitHub Stats", params.get("title-url"), &mut builder);
                    builder.body(body)
                },
                Err(e) => {
                    error!("Template error for user '{}': {}", username, e);
                    HttpResponse::InternalServerError().body(format!("Template error: {}", e))
                },
            }
        },
        Err(e) => {
            error!("Failed to get stats for user '{}': {}", username, e);
            HttpResponse::InternalServerError().body(e)
        },
    }
}

async fn svg_graph_handler(path: web::Path<String>, req: HttpRequest) -> impl Responder {
    let username = path.into_inner();
    let query = req.query_string();
    let params: HashMap<_, _> = url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
    let config = Config::from_env();
    match get_stats(&username).await {
        Ok(stats) => {
            let template = prepare_graph_template_data(&stats, &params, &config);
            let mut builder = HttpResponse::Ok();
            add_widget_headers("GitHub Contributions", params.get("title-url"), &mut builder);
            match template.render() {
                Ok(body) => builder
                    .content_type("image/svg+xml")
                    .insert_header(("Widget-Content-Type", "html"))
                    .body(body),
                Err(e) => HttpResponse::InternalServerError().body(format!("Template error: {}", e)),
            }
        },
        Err(e) => HttpResponse::InternalServerError().body(e),
    }
}

async fn graph_html_handler(path: web::Path<String>, req: HttpRequest) -> impl Responder {
    let raw = path.into_inner();
    let usernames: Vec<String> = raw
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if usernames.is_empty() {
        return HttpResponse::BadRequest().body("No username provided");
    }
    let query = req.query_string();
    let params: HashMap<_, _> = url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
    let config = Config::from_env();

    let mut stats_list = Vec::new();
    for username in &usernames {
        match get_stats(username).await {
            Ok(stats) => stats_list.push(stats),
            Err(e) => return HttpResponse::InternalServerError().body(e),
        }
    }

    // weeks 参数:只保留最近 N 周;默认 0 = 显示整年
    let weeks = params.get("weeks").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    if weeks > 0 {
        let keep = weeks * 7;
        for s in &mut stats_list {
            let n = s.daily_contributions.len();
            if n > keep {
                s.daily_contributions = s.daily_contributions[n - keep..].to_vec();
            }
        }
    }

    let mut views: Vec<GraphView> = Vec::new();
    let mut legend_shades: Vec<String> = Vec::new();
    if usernames.len() > 1 {
        let aggregate = crate::aggregate_stats(&usernames, &stats_list);
        let tpl = prepare_graph_template_data(&aggregate, &params, &config);
        legend_shades = tpl.color_shades.clone();
        let yearly = tpl.stats.yearly_contributions.clone();
        let svg = tpl.render().unwrap_or_default();
        views.push(GraphView { key: "all".to_string(), label: "All".to_string(), svg, hidden: false, yearly });
    }
    for (i, stats) in stats_list.iter().enumerate() {
        let tpl = prepare_graph_template_data(stats, &params, &config);
        let yearly = tpl.stats.yearly_contributions.clone();
        let svg = tpl.render().unwrap_or_default();
        views.push(GraphView {
            key: usernames[i].clone(),
            label: usernames[i].clone(),
            svg,
            hidden: !views.is_empty(),
            yearly,
        });
    }

    let show_select = views.len() > 1;
    let total = views.first().map(|v| v.yearly.clone()).unwrap_or_default();
    let template = ContributionGraphHtmlTemplate { views, show_select, total, legend_shades };
    let mut builder = HttpResponse::Ok();
    add_widget_headers("GitHub Contributions", params.get("title-url"), &mut builder);
    match template.render() {
        Ok(body) => builder
            .content_type("text/html")
            .body(body),
        Err(e) => HttpResponse::InternalServerError().body(format!("Template error: {}", e)),
    }
} 
