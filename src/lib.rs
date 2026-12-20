use serde::Deserialize;
use anyhow::{Result, anyhow};
use scraper::{Html, Selector};
use std::collections::HashMap;
use log::{info, error};

pub mod api;
pub mod color;
pub mod config;
pub mod templates;

#[derive(Debug, Deserialize, serde::Serialize, Clone)]
pub struct ContributionStats {
    pub username: String,
    pub today: u32,
    pub current_streak: u32,
    pub longest_streak: u32,
    pub high_score: HighScore,
    pub quartiles: [u32; 5],
    pub daily_contributions: Vec<(String, u32, String, u8)>, // (date, count, label, github level)
    pub yearly_contributions: String,
}

#[derive(Debug, Deserialize, serde::Serialize, Clone)]
pub struct HighScore {
    pub score: u32,
    pub date: String,
}

/// Derive all summary statistics from a raw daily series.
fn derive_stats(username: String, mut contributions: Vec<(String, u32, String, u8)>, yearly_contributions: String) -> ContributionStats {
    // Sort by date string (alphabetically, which works for YYYY-MM-DD)
    contributions.sort_by(|a, b| a.0.cmp(&b.0));

    let mut high_score = 0;
    let mut high_score_date = String::new();
    for (date, count, _, _) in &contributions {
        if *count > high_score {
            high_score = *count;
            high_score_date = date.clone();
        }
    }

    let counts: Vec<u32> = contributions.iter().map(|(_, c, _, _)| *c).collect();
    // Calculate quartiles
    let mut sorted = counts.clone();
    sorted.sort();
    let n = sorted.len();
    let quartiles = [
        *sorted.get(0).unwrap_or(&0),
        *sorted.get(n / 4).unwrap_or(&0),
        *sorted.get(n / 2).unwrap_or(&0),
        *sorted.get(3 * n / 4).unwrap_or(&0),
        *sorted.last().unwrap_or(&0),
    ];
    // Calculate streaks
    let mut current_streak = 0;
    let mut longest_streak = 0;
    let mut streak = 0;
    for &count in counts.iter().rev() {
        if count > 0 {
            streak += 1;
            if streak > longest_streak {
                longest_streak = streak;
            }
        } else {
            if current_streak == 0 {
                current_streak = streak;
            }
            streak = 0;
        }
    }
    if current_streak == 0 {
        current_streak = streak;
    }
    let today = *counts.last().unwrap_or(&0);
    ContributionStats {
        username,
        today,
        current_streak,
        longest_streak,
        high_score: HighScore { score: high_score, date: high_score_date },
        quartiles,
        daily_contributions: contributions,
        yearly_contributions,
    }
}

pub async fn fetch_contribution_stats(username: &str, _github_url: Option<&str>) -> Result<ContributionStats> {
    let url = format!("https://github.com/users/{}/contributions", username);
    info!("Fetching contributions for user '{}' from {}", username, url);
    let body = match reqwest::get(&url).await {
        Ok(resp) => {
            info!("Successfully fetched page for user '{}'.", username);
            match resp.text().await {
                Ok(text) => text,
                Err(e) => {
                    error!("Failed to read response text for user '{}': {}", username, e);
                    return Err(anyhow!("Failed to read response text: {}", e));
                }
            }
        },
        Err(e) => {
            error!("Failed to fetch page for user '{}': {}", username, e);
            return Err(anyhow!("Failed to fetch page: {}", e));
        }
    };
    let document = Html::parse_document(&body);

    // Build a map from td id to tooltip text
    let tooltip_selector = Selector::parse("tool-tip").unwrap();
    let mut tooltip_map = HashMap::new();
    for tooltip in document.select(&tooltip_selector) {
        if let Some(for_id) = tooltip.value().attr("for") {
            let text = tooltip.text().collect::<String>().trim().to_string();
            tooltip_map.insert(for_id.to_string(), text);
        }
    }

    // Parse yearly contributions as text from the h2 element
    let mut yearly_contributions = String::new();
    if let Ok(h2_selector) = Selector::parse("h2#js-contribution-activity-description") {
        if let Some(h2) = document.select(&h2_selector).next() {
            let text = h2.text().collect::<String>().trim().to_string();
            if let Some(num) = text.split_whitespace().next() {
                // 去掉千分位逗号(如 "1,234"),便于数值解析与聚合
                yearly_contributions = num.chars().filter(|c| c.is_ascii_digit()).collect();
            }
        }
    }

    let td_selector = Selector::parse("td.ContributionCalendar-day").unwrap();
    let mut contributions: Vec<(String, u32, String, u8)> = Vec::new();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    for td in document.select(&td_selector) {
        let date = td.value().attr("data-date").unwrap_or("").to_string();
        // GitHub 会输出当前周剩余的未来日期格子,跳过
        if date.is_empty() || date.as_str() > today.as_str() {
            continue;
        }
        let id = td.value().attr("id").unwrap_or("");
        let tooltip_text = tooltip_map.get(id);
        let count = tooltip_text
            .and_then(|text| parse_contribution_count(text))
            .unwrap_or(0);
        let label = tooltip_text.cloned().unwrap_or_default();
        let level = td
            .value()
            .attr("data-level")
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(0);
        contributions.push((date, count, label, level));
    }
    if contributions.is_empty() {
        error!("No contributions found for user {}", username);
        return Err(anyhow!("No contributions found for user {}", username));
    }
    Ok(derive_stats(username.to_string(), contributions, yearly_contributions))
}

/// Merge the daily series of several accounts into a single aggregated series.
pub fn aggregate_stats(usernames: &[String], stats_list: &[ContributionStats]) -> ContributionStats {
    use std::collections::BTreeMap;
    let mut merged: BTreeMap<String, (u32, Vec<String>)> = BTreeMap::new();
    for s in stats_list {
        for (date, count, _label, _level) in &s.daily_contributions {
            let entry = merged.entry(date.clone()).or_insert((0, Vec::new()));
            entry.0 += *count;
            if *count > 0 {
                entry.1.push(format!("{}: {}", s.username, count));
            }
        }
    }
    // 聚合序列没有 GitHub 的 level,按合并计数的四分位映射(模拟 GitHub 的分级方式)
    let mut counts: Vec<u32> = merged.values().map(|(c, _)| *c).collect();
    counts.sort_unstable();
    let n = counts.len();
    let quartiles = [
        *counts.first().unwrap_or(&0),
        *counts.get(n / 4).unwrap_or(&0),
        *counts.get(n / 2).unwrap_or(&0),
        *counts.get(3 * n / 4).unwrap_or(&0),
        *counts.last().unwrap_or(&0),
    ];
    let level_of = |count: u32| -> u8 {
        if count == 0 {
            0
        } else if count <= quartiles[1] {
            1
        } else if count <= quartiles[2] {
            2
        } else if count <= quartiles[3] {
            3
        } else {
            4
        }
    };
    let contributions: Vec<(String, u32, String, u8)> = merged
        .into_iter()
        .map(|(date, (count, parts))| {
            let label = if parts.is_empty() {
                format!("No contributions on {}", date)
            } else {
                format!("{} contributions on {} ({})", count, date, parts.join(" + "))
            };
            (date, count, label, level_of(count))
        })
        .collect();
    let yearly: u32 = stats_list
        .iter()
        .filter_map(|s| s.yearly_contributions.parse::<u32>().ok())
        .sum();
    derive_stats(usernames.join(", "), contributions, yearly.to_string())
}

fn parse_contribution_count(text: &str) -> Option<u32> {
    // Examples: "No contributions on July 14th.", "7 contributions on September 1st.", "1 contribution on November 3rd."
    if text.starts_with("No contributions") {
        Some(0)
    } else {
        text.split_whitespace().next()?.parse::<u32>().ok()
    }
}
