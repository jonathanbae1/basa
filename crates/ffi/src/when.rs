//! Dates, clocks and reminder times shared by every shell. The caller supplies `now` as a
//! local `YYYY-MM-DD HH:MM`; the core grammar never reads the clock.

use basa_core::daily::{self, Date};
use basa_core::when;
use basa_vault::personal::{self, ReminderChoice};

use crate::{FfiQuickDue, VaultError};

/// A local day (`YYYY-MM-DD`) and the `HH:MM` time when one was given.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiWhen {
    pub day: String,
    pub time: Option<String>,
}

/// A reminder time offered for a task.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiReminderChoice {
    pub kind: String,
    pub at_ms: i64,
}

/// Reads a full date or clock field. A clock alone stays on `day`, or is its next occurrence
/// when there is no day. A bare end clock earlier than `end_after` (the start `HH:MM`) moves to
/// the next day; an explicit earlier date does not.
#[uniffi::export]
pub fn read_task_when(
    text: String,
    day: Option<String>,
    now: String,
    end_after: Option<String>,
) -> Option<FfiWhen> {
    let (parsed, time) = when::read_near(&text, day.as_deref(), &now)?;
    let roll = end_after.as_deref().is_some_and(|start| {
        day.as_deref() == Some(parsed.as_str())
            && time.as_deref().is_some_and(|time| time < start)
            && when::read(&text, &now).is_none()
    });
    let day = if roll {
        let date = Date::parse(&parsed)?;
        daily::date_key(Date::from_days(date.days() + 1))
    } else {
        parsed
    };
    Some(FfiWhen { day, time })
}

/// The time a title ends in, when written as `at …` or Korean `오전`/`오후` (with optional `에`).
#[uniffi::export]
pub fn trailing_task_time(text: String, now: String) -> Option<FfiQuickDue> {
    let (title, (due, time)) = when::trailing(&text, &now)?;
    Some(FfiQuickDue { title, due, time })
}

/// The instant of a local day and time in milliseconds. A strict clock (`stored` false) rejects
/// a minute the clock skips or repeats; a stored clock moves forward from a gap and takes the
/// first repeated minute.
#[uniffi::export]
pub fn task_instant(day: String, time: String, stored: bool) -> Option<i64> {
    personal::task_instant(&day, &time, stored)
}

/// Reminder times still ahead of `now_ms` for a task due on `due` at `time`.
#[uniffi::export]
pub fn task_reminder_choices(
    due: Option<String>,
    time: Option<String>,
    now_ms: i64,
) -> Vec<FfiReminderChoice> {
    personal::reminder_choices(due.as_deref(), time.as_deref(), now_ms)
        .into_iter()
        .map(|ReminderChoice { kind, at_ms }| FfiReminderChoice {
            kind: kind.to_owned(),
            at_ms,
        })
        .collect()
}

/// Drops the cached device time zone so the next local time resolution reads it again.
#[uniffi::export]
pub fn reset_task_clock() -> Result<(), VaultError> {
    personal::reset_task_clock().map_err(|message| VaultError::Internal { message })
}

#[cfg(test)]
mod tests {
    use super::*;

    // A Monday.
    const NOW: &str = "2026-12-28 14:00";

    fn when(day: &str, time: Option<&str>) -> Option<FfiWhen> {
        Some(FfiWhen {
            day: day.to_owned(),
            time: time.map(str::to_owned),
        })
    }

    #[test]
    fn reads_english_and_korean_phrases() {
        for (text, day, time) in [
            ("tomorrow", "2026-12-29", None),
            ("tomorrow at 2pm", "2026-12-29", Some("14:00")),
            ("friday 3pm", "2027-01-01", Some("15:00")),
            ("Dec 31 09:30", "2026-12-31", Some("09:30")),
            ("금요일 오후 3시 30분", "2027-01-01", Some("15:30")),
            ("내일 오후 3시", "2026-12-29", Some("15:00")),
            ("in 1 hour", "2026-12-28", Some("15:00")),
            ("in 10 minutes", "2026-12-28", Some("14:10")),
            ("30분 뒤", "2026-12-28", Some("14:30")),
            ("2시간 후", "2026-12-28", Some("16:00")),
        ] {
            assert_eq!(
                read_task_when(text.into(), None, NOW.into(), None),
                when(day, time),
                "{text:?}"
            );
        }
        for text in ["", "  ", "soon", "25:00", "tomorrow 25:00", "meet tomorrow"] {
            assert_eq!(
                read_task_when(text.into(), Some("2026-12-30".into()), NOW.into(), None),
                None,
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_matching_weekday_is_next_week_after_that_time() {
        assert_eq!(
            read_task_when("friday 3pm".into(), None, "2027-01-01 16:00".into(), None),
            when("2027-01-08", Some("15:00"))
        );
        assert_eq!(
            read_task_when(
                "금요일 오후 3시".into(),
                None,
                "2027-01-01 16:00".into(),
                None
            ),
            when("2027-01-08", Some("15:00"))
        );
    }

    #[test]
    fn an_hour_may_cross_midnight_and_a_month_clamps() {
        assert_eq!(
            read_task_when("in 1 hour".into(), None, "2026-12-28 23:30".into(), None),
            when("2026-12-29", Some("00:30"))
        );
        assert_eq!(
            read_task_when("next month".into(), None, "2027-01-31 14:00".into(), None),
            when("2027-02-01", None)
        );
    }

    #[test]
    fn a_bare_clock_stays_on_the_day_or_is_the_next_one() {
        assert_eq!(
            read_task_when("15:44".into(), Some("2026-12-30".into()), NOW.into(), None),
            when("2026-12-30", Some("15:44"))
        );
        assert_eq!(
            read_task_when("15:44".into(), None, NOW.into(), None),
            when("2026-12-28", Some("15:44"))
        );
        assert_eq!(
            read_task_when("9am".into(), None, NOW.into(), None),
            when("2026-12-29", Some("09:00"))
        );
    }

    #[test]
    fn a_bare_end_clock_earlier_than_the_start_rolls_over() {
        assert_eq!(
            read_task_when(
                "01:00".into(),
                Some("2026-12-28".into()),
                "2026-12-28 23:00".into(),
                Some("23:00".into())
            ),
            when("2026-12-29", Some("01:00"))
        );
        assert_eq!(
            read_task_when(
                "2026-12-28 01:00".into(),
                Some("2026-12-28".into()),
                "2026-12-28 23:00".into(),
                Some("23:00".into())
            ),
            when("2026-12-28", Some("01:00"))
        );
    }

    #[test]
    fn a_title_gives_up_only_an_explicit_ending_time() {
        assert_eq!(
            trailing_task_time("wake me up at 15:44".into(), NOW.into()),
            Some(FfiQuickDue {
                title: "wake me up".into(),
                due: "2026-12-28".into(),
                time: Some("15:44".into()),
            })
        );
        assert_eq!(
            trailing_task_time("약 먹기 오후 3시에".into(), NOW.into()),
            Some(FfiQuickDue {
                title: "약 먹기".into(),
                due: "2026-12-28".into(),
                time: Some("15:00".into()),
            })
        );
        for text in ["Look at 3 homes", "at 15:44", "Lunch 12:30", "Meet at noon"] {
            assert_eq!(
                trailing_task_time(text.into(), NOW.into()),
                None,
                "{text:?}"
            );
        }
    }

    #[test]
    fn task_instants_reject_bad_clocks() {
        assert_eq!(
            task_instant("2026-12-30".into(), "25:00".into(), false),
            None
        );
        assert_eq!(
            task_instant("2026-02-30".into(), "09:00".into(), false),
            None
        );
        assert_eq!(
            task_instant("2026-12-30".into(), "9:00".into(), false),
            None
        );
        let instant = task_instant("2026-12-30".into(), "09:00".into(), false);
        assert!(instant.is_some());
        assert_eq!(
            task_instant("2026-12-30".into(), "09:00".into(), true),
            instant
        );
    }

    #[test]
    fn reminder_choices_are_filtered_and_ordered() {
        let due_ms = task_instant("2099-01-02".into(), "15:00".into(), false).unwrap();
        let now_ms = due_ms - 2 * 1440 * 60_000;
        let choices =
            task_reminder_choices(Some("2099-01-02".into()), Some("15:00".into()), now_ms);
        let kinds: Vec<&str> = choices.iter().map(|c| c.kind.as_str()).collect();
        assert_eq!(kinds, ["due", "before10", "before60", "beforeDay"]);
        assert_eq!(choices[0].at_ms, due_ms);
        assert_eq!(choices[1].at_ms, due_ms - 10 * 60_000);

        let untimed = task_reminder_choices(Some("2099-01-02".into()), None, now_ms);
        let kinds: Vec<&str> = untimed.iter().map(|c| c.kind.as_str()).collect();
        assert_eq!(kinds, ["day9", "previous9"]);

        let soon = task_reminder_choices(None, None, now_ms);
        let kinds: Vec<&str> = soon.iter().map(|c| c.kind.as_str()).collect();
        assert_eq!(kinds, ["in10", "in60"]);
        assert_eq!(soon[0].at_ms, now_ms + 10 * 60_000);
        assert_eq!(soon[1].at_ms, now_ms + 60 * 60_000);

        assert!(
            task_reminder_choices(Some("2099-01-02".into()), Some("15:00".into()), due_ms)
                .is_empty()
        );
    }

    #[test]
    fn resetting_the_clock_succeeds() {
        assert!(reset_task_clock().is_ok());
    }
}
