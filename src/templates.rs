use askama::Template;

pub struct GraphCell {
    pub date: String,
    pub count: u32,
    pub col: usize,
    pub row: usize,
    pub color: String,
    pub hover_text: String,
}

#[derive(Template)]
#[template(path = "stats.html")]
pub struct ContributionStatsTemplate<'a> {
    pub stats: &'a crate::ContributionStats,
    pub show_quartiles: bool,
    pub quartiles_string: String,
}

#[derive(Template)]
#[template(path = "svg_graph.svg")]
pub struct ContributionSvgGraphTemplate<'a> {
    pub stats: &'a crate::ContributionStats,
    pub max_count: u32,
    pub cells: Vec<GraphCell>,
    pub show_months: bool,
    pub svg_height: String,
    pub font_size: String,
    pub show_weekdays: bool,
    pub primary_color: String,
    pub color_shades: Vec<String>,
    pub month_labels: Vec<(usize, String)>,
    pub weekday_labels: Vec<(usize, &'static str)>,
    pub cell_radius: u32,
    pub view_box_right: usize,
    pub view_box_bottom: usize,
    pub label_offset: usize,
    pub top_offset: usize,
    pub total_font_size: String,
}

pub struct GraphView {
    pub key: String,
    pub label: String,
    pub svg: String,
    pub hidden: bool,
    pub yearly: String,
}

#[derive(Template)]
#[template(path = "graph.html")]
pub struct ContributionGraphHtmlTemplate {
    pub views: Vec<GraphView>,
    pub show_select: bool,
    pub total: String,
    pub legend_shades: Vec<String>,
}

