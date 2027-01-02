//! Database schema and the row projections shared by views and the app door.

mod display;
mod group;
pub mod number_format;
mod query;
pub mod row_ids;
mod rows;
mod schema;
pub mod sub_items;
mod values;
pub mod views;

pub use display::format_value;
pub use group::{RowGroup, group_rows, group_rows_with};
pub use query::{
    filter_ops_for, matches_filter, sort_rows, visible_refs, visible_rows, visible_rows_with,
};
pub use rows::{CREATED_PROP, TITLE_PROP, UPDATED_PROP, find_database_of, rows_of, value_of};
pub use schema::{
    VIEW_LABELS, default_database, new_option, new_view, prop_type, result_type, type_name,
};
pub use sub_items::{SubItemNode, sub_item_parents, sub_item_tree, would_cycle, would_cycle_in};
pub(crate) use values::valid_date;
pub use values::{convert_value, database_from_table, options_from_values, parse_cell_value};
pub use views::{
    CalcCell, ChartPoint, ChartSeries, calc_values, calc_values_with, chart_series,
    chart_series_with,
};

pub(crate) use schema::standard_views;
pub(crate) use values::is_web_url;
