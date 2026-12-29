//! The retrieval tools as a caller names them: JSON arguments in, one reply within its budget out.
//!
//! The command line, the MCP server and the assistant all answer through `call`, each with a `Reader` over its own
//! scope. No argument can widen that scope.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::budget::{self, Budget, Fit, Part, Read, ReadRequest};
use super::database::{self, GroupsRequest, Name, RowsRequest, Selection, Target};
use super::error::{Result, RetrievalError};
use super::listing::PageRequest;
use super::map;
use super::passages::{self, Extent, OutlineRequest, SearchRequest};
use super::reader::Reader;
use super::source::Spot;
use crate::session::PageRef;
use basa_core::daily::Date;
use basa_core::ops::{RejectCode, Revision};

pub const QUERY_DATABASE: &str = "query_database";
pub const FIND_PASSAGES: &str = "find_passages";
pub const OUTLINE_PAGE: &str = "outline_page";
pub const READ_PARTS: &str = "read_parts";
pub const WORKSPACE_MAP: &str = "workspace_map";

/// Items in one reply when the caller gives no `limit`. The budget usually ends it first.
pub const ITEMS_DEFAULT: usize = 50;
pub const ITEMS_MAX: usize = 200;
/// Passages quoted from each page when the caller does not say: the best one. `more_passages` counts the others.
pub const PER_PAGE_DEFAULT: usize = 1;

/// The caller's time.
#[derive(Debug, Clone)]
pub struct Clock {
    /// The local day, `YYYY-MM-DD`.
    pub today: String,
    /// Milliseconds since 1970.
    pub now: f64,
}

pub fn call(reader: &Reader, tool: &str, args: Map<String, Value>, clock: &Clock) -> Result<Value> {
    let mut args = Args(args);
    let budget = Budget::new(args.take("max_tokens")?, args.take("max_bytes")?)?;
    let limit = args.take("limit")?.unwrap_or(ITEMS_DEFAULT);
    if limit > ITEMS_MAX {
        return Err(RetrievalError::bad_argument(
            "limit",
            format!("limit is at most {ITEMS_MAX}"),
        ));
    }
    let cursor: Option<String> = args.take("cursor")?;
    let paging = PageRequest::new(limit, cursor.as_deref())?;
    match tool {
        QUERY_DATABASE => query(reader, args, paging, budget, clock),
        FIND_PASSAGES => {
            let after: Option<String> = args.take("modified_after")?;
            let before: Option<String> = args.take("modified_before")?;
            let (modified_from, modified_before) =
                modified_range(after.as_deref(), before.as_deref())?;
            let request = SearchRequest {
                modified_from,
                modified_before,
                query: args.need("query")?,
                within: args
                    .take::<Vec<String>>("within")?
                    .unwrap_or_default()
                    .into_iter()
                    .map(page_ref)
                    .collect(),
                per_page: args.take("per_page")?.unwrap_or(PER_PAGE_DEFAULT),
                now: clock.now,
                paging,
            };
            let ranking: Option<String> = args.take("ranking")?;
            args.finish()?;
            match ranking.as_deref() {
                None => fitted(budget, passages::search(reader, &request)?),
                Some("relevance") => fitted(budget, passages::search_relevance(reader, &request)?),
                Some(_) => Err(RetrievalError::bad_argument(
                    "ranking",
                    "ranking is \"relevance\", or left out",
                )),
            }
        }
        OUTLINE_PAGE => {
            let request = OutlineRequest {
                page: page_ref(args.need("page")?),
                paging,
            };
            args.finish()?;
            fitted(budget, passages::outline(reader, &request)?)
        }
        READ_PARTS => {
            let request = ReadRequest {
                reads: args
                    .need::<Vec<PartArg>>("parts")?
                    .into_iter()
                    .map(PartArg::read)
                    .collect::<Result<_>>()?,
                paging,
            };
            args.finish()?;
            fitted(budget, budget::read(reader, &request)?)
        }
        WORKSPACE_MAP => {
            let request = map::Request {
                page: args.take("page")?.map(page_ref),
                part: args.take("part")?.unwrap_or(map::Part::Children),
                totals: args.take("totals")?.unwrap_or(false),
                paging,
            };
            args.finish()?;
            fitted(budget, map::map(reader, &request)?)
        }
        _ => Err(RetrievalError::bad_argument(
            "tool",
            format!("no retrieval tool {tool}"),
        )),
    }
}

fn query(
    reader: &Reader,
    mut args: Args,
    page: PageRequest,
    budget: Budget,
    clock: &Clock,
) -> Result<Value> {
    let selection = Selection {
        database: Target {
            name: database_name(reader, args.need("database")?),
            within: args.take("within")?.map(page_ref),
        },
        view: args.take("view")?,
        filter: args.take("filter").map_err(|_| filter_form("filter"))?,
        classes: args
            .take("classes")
            .map_err(|_| filter_form("classes"))?
            .unwrap_or_default(),
        today: clock.today.clone(),
    };
    let aggregate = args.take("aggregate")?.unwrap_or_default();
    if let Some(by) = args.take("group_by")? {
        let request = GroupsRequest {
            selection,
            by,
            date_unit: args.take("date_unit")?,
            largest_first: args.take("largest_first")?.unwrap_or(false),
            aggregate,
            page,
        };
        args.finish()?;
        fitted(budget, database::groups(reader, &request)?)
    } else {
        let request = RowsRequest {
            selection,
            select: args.take("select")?.unwrap_or_default(),
            sort: args.take("sort")?.unwrap_or_default(),
            aggregate,
            page,
        };
        args.finish()?;
        fitted(budget, database::rows(reader, &request)?)
    }
}

/// The times, in milliseconds since 1970, from which and before which a page was changed. Both days are UTC days, and
/// neither is in the range itself.
pub fn modified_range(
    after: Option<&str>,
    before: Option<&str>,
) -> Result<(Option<f64>, Option<f64>)> {
    let midnight = |argument: &str, day: Option<&str>, later: i64| {
        day.map(|text| {
            Date::parse(text)
                .map(|date| ((date.days() + later) * 86_400_000) as f64)
                .ok_or_else(|| {
                    RetrievalError::bad_argument(
                        argument,
                        format!("{argument} must be a YYYY-MM-DD date"),
                    )
                })
        })
        .transpose()
    };
    Ok((
        midnight("modified_after", after, 1)?,
        midnight("modified_before", before, 0)?,
    ))
}

/// Serde can only say that no form of a filter fits.
fn filter_form(argument: &str) -> RetrievalError {
    let lead = if argument == "classes" {
        "classes is a list of {\"name\", \"filter\"}; a filter"
    } else {
        "filter"
    };
    RetrievalError::bad_argument(
        argument,
        format!(
            "{lead} is {{\"property\", \"op\", \"value\"}}, {{\"all\": [filters]}} or {{\"any\": [filters]}}"
        ),
    )
}

/// Shorten `reply` to the budget. The last step: what is counted is what is sent.
fn fitted<R: Fit>(budget: Budget, mut reply: R) -> Result<Value> {
    budget.fit(&mut reply)?;
    serde_json::to_value(&reply)
        .map_err(|error| RetrievalError::new(RejectCode::Internal, "internal", error.to_string()))
}

/// A path when it ends in `.md`, else an id.
fn page_ref(text: String) -> PageRef {
    if text.to_ascii_lowercase().ends_with(".md") {
        PageRef::Path(text)
    } else {
        PageRef::Id(text)
    }
}

/// `asked` is a path, the id of a page the caller may read, or else a title. A title can look like an id.
fn database_name(reader: &Reader, asked: String) -> Name {
    match page_ref(asked) {
        PageRef::Id(asked) if reader.page(&PageRef::Id(asked.clone())).is_err() => {
            Name::Title(asked)
        }
        page => Name::Page(page),
    }
}

/// The arguments not yet taken.
struct Args(Map<String, Value>);

impl Args {
    fn take<T: DeserializeOwned>(&mut self, name: &str) -> Result<Option<T>> {
        match self.0.remove(name) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => serde_json::from_value(value)
                .map(Some)
                .map_err(|error| RetrievalError::bad_argument(name, format!("{name}: {error}"))),
        }
    }

    fn need<T: DeserializeOwned>(&mut self, name: &str) -> Result<T> {
        self.take(name)?
            .ok_or_else(|| RetrievalError::bad_argument(name, format!("{name} is required")))
    }

    /// Whatever is left is a mistake, or does not go with the others. Silence would answer another question.
    fn finish(self) -> Result<()> {
        match self.0.keys().next() {
            Some(name) => Err(RetrievalError::bad_argument(
                name,
                format!("{name} is not an argument here"),
            )),
            None => Ok(()),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PartArg {
    page: String,
    spot: Option<Spot>,
    #[serde(default)]
    around: usize,
    extent: Option<String>,
    revision: Option<Revision>,
    #[serde(default)]
    from: usize,
}

impl PartArg {
    fn read(self) -> Result<Read> {
        let part = match (self.spot, self.extent) {
            (Some(_), Some(_)) => {
                return Err(RetrievalError::bad_argument(
                    "parts",
                    "a part takes spot or extent, not both",
                ));
            }
            (Some(spot), None) => Part::Spot {
                spot,
                around: self.around,
            },
            (None, Some(extent)) => Part::Extent(extent.parse::<Extent>()?),
            (None, None) => Part::Whole,
        };
        Ok(Read {
            page: page_ref(self.page),
            part,
            revision: self.revision,
            from: self.from,
        })
    }
}
