import { existsSync, readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { axisOf, dayKey, dayNumber, ZOOMS } from './database';
import type { Axis, Tick, Zoom } from './database';

const matchingIcu = process.versions.icu?.startsWith('78.') === true;
if (!matchingIcu) console.warn(`Skipping recorded axis labels: expected ICU 78.x, got ${process.versions.icu}. Re-record the oracle before updating the guard.`);
const zone = (first: string, last: string, zoom: Zoom, locale?: string) => axisOf(dayNumber(first)!, dayNumber(last)!, zoom, locale);
const labels = ({ ticks, groups }: Axis) => [ticks.map((tick) => tick.label), groups.map((tick) => tick.label)];
const days = (n: number, count: number) => Array.from({ length: count }, (_, i) => String(n + i));
const months = (locale: string) => zone('2026-11-01', '2027-01-31', 'month', locale);
const novemberDay = (locale: string) => zone('2026-11-11', '2026-11-20', 'day', locale);
const novemberWeek = (locale: string) => zone('2026-11-09', '2026-12-06', 'week', locale);
const newYearWeek = (locale: string) => zone('2025-12-29', '2026-01-04', 'week', locale);
const quarters = (locale: string) => zone('2026-10-01', '2027-06-30', 'quarter', locale);
const years = (locale: string) => zone('2025-01-01', '2027-12-31', 'year', locale);

it.skipIf(!matchingIcu)('recorded axis strings use ICU 78.x', () => {
  expect(process.versions.icu).toMatch(/^78\./);
});

describe.skipIf(!matchingIcu)('recorded axis labels (ICU 78.x)', () => {
  it('axis_labels_en', () => {
    expect(labels(months('en'))).toEqual([['Nov', 'Dec', 'Jan'], ['2026', '2027']]);
    expect(months('en').ticks.map((tick) => tick.days)).toEqual([30, 31, 31]);
    expect(labels(novemberDay('en'))).toEqual([days(11, 10), ['November 2026']]);
    expect(labels(novemberWeek('en'))).toEqual([['Nov 9', 'Nov 16', 'Nov 23', 'Nov 30'], ['November 2026', 'December 2026']]);
    expect(labels(newYearWeek('en'))).toEqual([['Dec 29'], ['December 2025', 'January 2026']]);
    expect(labels(quarters('en'))).toEqual([['Q4', 'Q1', 'Q2'], ['2026', '2027']]);
    expect(labels(years('en'))).toEqual([['2025', '2026', '2027'], []]);
  });

  it('axis_labels_ko', () => {
    expect(labels(months('ko'))).toEqual([['11월', '12월', '1월'], ['2026', '2027']]);
    expect(labels(novemberDay('ko'))).toEqual([days(11, 10), ['2026년 11월']]);
    expect(labels(novemberWeek('ko'))).toEqual([['11월 9일', '11월 16일', '11월 23일', '11월 30일'], ['2026년 11월', '2026년 12월']]);
    expect(labels(newYearWeek('ko'))).toEqual([['12월 29일'], ['2025년 12월', '2026년 1월']]);
    expect(labels(zone('2026-12-27', '2027-01-09', 'day', 'ko'))).toEqual([[...days(27, 5), ...days(1, 9)], ['2026년 12월', '2027년 1월']]);
    expect(labels(quarters('ko'))).toEqual(labels(quarters('en')));
    expect(labels(years('ko'))).toEqual(labels(years('en')));
  });

  it('axis_labels_de', () => {
    expect(labels(months('de'))).toEqual([['Nov', 'Dez', 'Jan'], ['2026', '2027']]);
    expect(labels(novemberDay('de'))).toEqual([days(11, 10), ['November 2026']]);
    expect(labels(novemberWeek('de'))).toEqual([['9. Nov.', '16. Nov.', '23. Nov.', '30. Nov.'], ['November 2026', 'Dezember 2026']]);
    expect(labels(zone('2026-03-30', '2026-04-12', 'week', 'de'))).toEqual([['30. März', '6. Apr.'], ['März 2026', 'April 2026']]);
    expect(labels(newYearWeek('de'))).toEqual([['29. Dez.'], ['Dezember 2025', 'Januar 2026']]);
    expect(labels(quarters('de'))).toEqual(labels(quarters('en')));
    expect(labels(years('de'))).toEqual(labels(years('en')));
  });

  it('axis_day_ticks_and_year_group_labels_are_not_localised', () => {
    for (const locale of ['ko', 'de', 'ja']) {
      expect(labels(novemberDay(locale))[0]).toEqual(days(11, 10));
      expect(labels(months(locale))[1]).toEqual(['2026', '2027']);
      expect(labels(quarters(locale))[1]).toEqual(['2026', '2027']);
    }
  });

  it('axis_formats_the_civil_date_not_the_machine_zone', () => {
    expect(labels(months('en'))[0]).toEqual(['Nov', 'Dec', 'Jan']);
    expect(novemberWeek('en').ticks[0]?.label).toBe('Nov 9');
  });

  it('axis_formats_years_below_100_and_below_1', () => {
    expect(labels(axisOf(-719165, -719155, 'day', 'en'))[1]).toEqual(['December 1', 'January 1']);
    expect(labels(axisOf(-719165, -719155, 'month', 'en'))).toEqual([['Dec', 'Jan'], ['0', '1']]);
    expect(labels(axisOf(-719165, -719155, 'year', 'en'))[0]).toEqual(['0', '1']);
  });

  it('axis_invalid_locale_throws_range_error_for_day_week_month_only', () => {
    const a = dayNumber('2026-11-01')!, b = dayNumber('2027-01-31')!;
    const invalid = 'not a locale!!';
    for (const zoom of ['day', 'week', 'month'] as const) {
      expect(() => axisOf(a, b, zoom, invalid)).toThrow(RangeError);
      expect(() => axisOf(b, a, zoom, invalid)).toThrow(RangeError);
    }
    for (const zoom of ['quarter', 'year'] as const) expect(() => axisOf(a, b, zoom, invalid)).not.toThrow();
    for (const zoom of ZOOMS) expect(axisOf(-719162, 2932896, zoom, invalid).truncated).toBe(true);
  });

  it('axis_passes_the_locale_through_untouched', () => {
    expect(labels(months('en-US'))).toEqual(labels(months('en')));
    expect(labels(months('EN'))).toEqual(labels(months('en')));
    expect(novemberWeek('zh-Hans-CN').ticks[0]?.label).toBe('11月9日');
    const defaultLabel = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric', timeZone: 'UTC' }).format(new Date('2026-11-09'));
    expect(zone('2026-11-09', '2026-11-20', 'week').ticks[0]?.label).toBe(defaultLabel);
  });

  const oracle = join(process.env.A4_ORACLE_DIR ?? join(homedir(), 'Documents/basa-oss-work/a4-probes/observed'), 'p_timeline_i.json');
  it.skipIf(!existsSync(oracle))('axis wrapper agrees with recorded labels', () => {
    const fixture = JSON.parse(readFileSync(oracle, 'utf8')) as { axisOf: Record<string, { ok: unknown }> };
    const compact = ({ day, days, label }: Tick) => [dayKey(day), days, label];
    for (const [key, { ok }] of Object.entries(fixture.axisOf)) {
      const [window, zoom, locale] = key.split(':') as [string, Zoom, string];
      if (!['en', 'ko', 'de'].includes(locale)) continue;
      const [first, last] = window.split('..') as [string, string];
      const { ticks, groups, truncated } = zone(first, last, zoom, locale);
      expect({ ticks: ticks.map(compact), groups: groups.map(compact), truncated }, key).toEqual(ok);
    }
  });
});
