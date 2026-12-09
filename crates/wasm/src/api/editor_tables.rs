use basa_core::editor::{media, menu, slash, turn};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Args, Func, Res};

pub const TABLE: &[(&str, Func)] = &[
    ("slashItems", |_| Ok(json!(slash::slash_items()))),
    ("slashSearch", slash_search),
    ("turnTargets", |_| Ok(json!(turn::turn_targets()))),
    ("isTurnTarget", is_turn_target),
    ("blockKind", block_kind),
    ("blockMenu", block_menu),
    ("tableGripMenu", table_grip_menu),
    ("inlineToolbar", |_| Ok(json!(menu::inline_toolbar()))),
    ("linkMenu", |_| Ok(json!(menu::link_menu()))),
    ("blockCounts", |args| {
        Ok(json!(menu::block_counts(&texts(args, 0)?)))
    }),
    ("resolveMediaPath", resolve_media_path),
    ("vaultFileUrl", |args| {
        Ok(json!(media::vault_file_url(args.str(0)?)))
    }),
    ("mediaKind", |args| {
        Ok(json!(media::media_kind(args.str(0)?)))
    }),
    ("youtubeId", |args| {
        Ok(json!(media::youtube_id(args.str(0)?)))
    }),
];

fn texts<'a>(args: &'a Args, index: usize) -> Res<Vec<&'a str>> {
    args.array(index)?
        .iter()
        .map(|entry| {
            <&str>::deserialize(entry).map_err(|e| format!("argument {index}: {e}").into())
        })
        .collect()
}

fn slash_search(args: &Args) -> Res<Value> {
    let hits = slash::slash_search(args.str(0)?, &texts(args, 1)?, &texts(args, 2)?)
        .map_err(|error| error.0)?;
    Ok(json!(hits))
}

fn is_turn_target(args: &Args) -> Res<Value> {
    let Some(kind) = args.get(0).as_str() else {
        return Ok(Value::Null);
    };
    // JSON 1 and 1.0 both represent the same valid touch-bar level.
    let level = args
        .get(1)
        .as_f64()
        .filter(|n| (1.0..=6.0).contains(n) && n.fract() == 0.0)
        .map(|n| n as i64);
    Ok(json!(turn::is_turn_target(kind, level)))
}

fn optional_string<'a>(args: &'a Args, index: usize) -> Res<Option<&'a str>> {
    if args.get(index).is_null() {
        Ok(None)
    } else {
        args.str(index).map(Some)
    }
}

fn block_kind(args: &Args) -> Res<Value> {
    Ok(json!(turn::block_kind(
        args.str(0)?,
        optional_string(args, 1)?,
        args.opt_i64(2)?
    )))
}

fn block_menu(args: &Args) -> Res<Value> {
    let (surface, entries) = menu::block_menu(&args.typed(0)?);
    Ok(json!({ "surface": surface, "entries": entries }))
}

fn table_grip_menu(args: &Args) -> Res<Value> {
    let (surface, entries) = menu::table_grip_menu(
        args.typed(0)?,
        args.usize(1)?,
        args.usize(2)?,
        args.usize(3)?,
        args.typed(4)?,
    );
    Ok(json!({ "surface": surface, "entries": entries }))
}

fn resolve_media_path(args: &Args) -> Res<Value> {
    Ok(json!(media::resolve_media_path(
        args.str(0)?,
        optional_string(args, 1)?,
        args.typed(2)?
    )))
}
