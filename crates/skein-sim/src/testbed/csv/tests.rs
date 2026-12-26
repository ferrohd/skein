// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the files' values and columns.

use std::collections::BTreeMap;
use std::fs;

use proptest::prelude::*;

use super::*;

/// `value`, as a file writes it in its field.
fn field<const D: usize>(value: impl Into<Fixed<D>>) -> String {
    let mut csv = ::csv::WriterBuilder::new()
        .has_headers(false)
        .from_writer(Vec::new());
    csv.serialize([value.into()]).expect("written");
    let line = String::from_utf8(csv.into_inner().expect("flushed")).expect("text");
    line.trim_end().to_owned()
}

#[test]
fn each_value_is_written_as_its_column_wrote_it_before_one_type_wrote_them_all() {
    // The text each column's own type wrote for the value before #472, from 0 to the largest it
    // held: `RunTime`, `Percent`, `Kilos` and `Hundreds`, as recorded from them at 858f48b.
    for (case, text, before) in [
        ("a time of 0", field::<6>(0_u64), "0.000000"),
        ("a time of 1 µs", field::<6>(1_u64), "0.000001"),
        ("a time under 1 s", field::<6>(999_999_u64), "0.999999"),
        ("a time of 1 s", field::<6>(1_000_000_u64), "1.000000"),
        ("a time", field::<6>(12_345_678_u64), "12.345678"),
        (
            "the latest time",
            field::<6>(u64::MAX),
            "18446744073709.551615",
        ),
        ("a share of 0", field::<4>(0_u64), "0.0000"),
        ("a share of 1 µs", field::<4>(1_u64), "0.0001"),
        ("a share under 1 %", field::<4>(9_999_u64), "0.9999"),
        ("a share of 1 %", field::<4>(10_000_u64), "1.0000"),
        ("a share", field::<4>(2176_u64), "0.2176"),
        (
            "the largest share",
            field::<4>(u64::MAX),
            "1844674407370955.1615",
        ),
        ("a throughput of 0", field::<3>(0_u32), "0.000"),
        ("a throughput of 1 kbit/s", field::<3>(1_u32), "0.001"),
        ("a throughput under 1 Mb/s", field::<3>(999_u32), "0.999"),
        ("a throughput of 1 Mb/s", field::<3>(1000_u32), "1.000"),
        ("a throughput", field::<3>(61_616_u32), "61.616"),
        (
            "the largest throughput",
            field::<3>(u32::MAX),
            "4294967.295",
        ),
        ("a bitrate of 0", field::<1>(0_u32), "0.0"),
        ("a bitrate under 1 Mb/s", field::<1>(9_u32), "0.9"),
        ("a bitrate of 1 Mb/s", field::<1>(10_u32), "1.0"),
        ("a bitrate", field::<1>(1440_u32), "144.0"),
        ("the largest bitrate", field::<1>(u32::MAX), "429496729.5"),
    ] {
        assert_eq!(text, before, "{case}");
    }
}

#[test]
fn a_time_is_written_to_the_microsecond_below_it_and_read_back_as_that() {
    for (case, time, text, read) in [
        (
            "a nanosecond",
            Duration::from_nanos(1),
            "0.000000",
            Duration::ZERO,
        ),
        (
            "just under 2 µs",
            Duration::from_nanos(1_999),
            "0.000001",
            Duration::from_micros(1),
        ),
        (
            "a time to the µs",
            Duration::from_micros(12_345_678),
            "12.345678",
            Duration::from_micros(12_345_678),
        ),
        // Before #472, 18446744073709551615.999999: no run lasts 584 942 years.
        (
            "beyond u64::MAX µs",
            Duration::MAX,
            "18446744073709.551615",
            Duration::from_micros(u64::MAX),
        ),
    ] {
        let written = RunTime::of(time);
        assert_eq!(written.to_string(), text, "{case}");
        assert_eq!(written.duration(), read, "{case}");
    }
}

#[test]
fn a_duration_in_whole_units_is_those_below_it_up_to_a_u64() {
    for (case, duration, ms, us) in [
        ("none", Duration::ZERO, 0, 0),
        ("just under 2 µs", Duration::from_nanos(1_999), 0, 1),
        ("just under 2 ms", Duration::from_micros(1_999), 1, 1_999),
        ("beyond a u64", Duration::MAX, u64::MAX, u64::MAX),
    ] {
        assert_eq!((millis(duration), micros(duration)), (ms, us), "{case}");
    }
}

/// `text`, refused as a number of `D` decimals.
fn refused<const D: usize>(text: &str) -> Result<Fixed<D>, FixedError> {
    Err(FixedError {
        text: text.to_owned(),
        decimals: D,
    })
}

/// Every way a text is not a number of `D` decimals as the files write one, each refused.
fn refusals<const D: usize>() {
    let one = format!("1.{}", "0".repeat(D));
    let largest = field::<D>(u64::MAX);
    // u64::MAX, 18446744073709551615, ends in 5: one unit more.
    let beyond = format!("{}6", largest.strip_suffix('5').expect("a 5"));
    for (case, text) in [
        ("a plus sign", format!("+{one}")),
        ("a minus sign", format!("-{one}")),
        ("an exponent", format!("{one}e0")),
        ("an exponent alone", format!("1e{D}")),
        ("a decimal too many", format!("{one}0")),
        (
            "a decimal too few",
            one.strip_suffix('0').expect("a 0").to_owned(),
        ),
        ("no point", one.replace('.', "")),
        ("a comma", one.replace('.', ",")),
        ("a second point", format!("{one}.0")),
        ("no whole part", one.replace("1.", ".")),
        ("a space before", format!(" {one}")),
        ("a space after", format!("{one} ")),
        ("a digit of another script", one.replace('1', "١")),
        ("infinity", "inf".to_owned()),
        ("not a number", "NaN".to_owned()),
        ("nothing", String::new()),
        ("a unit beyond a u64", beyond),
        (
            "a whole part beyond a u64",
            format!("18446744073709551616.{}", "0".repeat(D)),
        ),
    ] {
        assert_eq!(text.parse::<Fixed<D>>(), refused::<D>(&text), "{D}: {case}");
    }
    let ten_to_d: u64 = one.replace('.', "").parse().expect("10 to the D");
    assert_eq!(one.parse(), Ok(Fixed::<D>::from(ten_to_d)), "{D}");
    assert_eq!(largest.parse(), Ok(Fixed::<D>::from(u64::MAX)), "{D}");
}

#[test]
fn a_text_that_is_not_digits_a_point_and_its_decimals_is_refused_with_any_decimals() {
    refusals::<1>();
    refusals::<3>();
    refusals::<4>();
    refusals::<6>();
    assert_eq!(
        "1.000".parse::<Fixed<4>>().map_err(|e| e.to_string()),
        Err("not a number with 4 decimals: \"1.000\"".to_owned())
    );
    assert_eq!(
        "1.00".parse::<Fixed<1>>().map_err(|e| e.to_string()),
        Err("not a number with 1 decimal: \"1.00\"".to_owned())
    );
}

#[test]
fn leading_zeros_are_read_as_they_were_before_one_type_read_them_all() {
    assert_eq!(
        "007.000000".parse::<RunTime>().map(RunTime::duration),
        Ok(Duration::from_secs(7))
    );
    assert_eq!("00.2176".parse(), Ok(Fixed::<4>::from(2176_u64)));
}

/// That `units` with `D` decimals reads back as written, and that up to 2^53 units, it is the
/// `f64` its text is.
fn round_trip<const D: usize>(units: u64) -> Result<(), TestCaseError> {
    let value = Fixed::<D>::from(units);
    let text = field(value);
    prop_assert_eq!(text.parse(), Ok(value), "{}", text);
    if units <= F64_EXACT {
        let parsed: f64 = text.parse().expect("a number");
        prop_assert_eq!(value.to_f64().to_bits(), parsed.to_bits(), "{}", text);
    }
    Ok(())
}

/// 2^53: an `f64` holds every integer up to it exactly.
const F64_EXACT: u64 = 9_007_199_254_740_992;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn any_value_reads_back_as_written_with_any_decimals(units in any::<u64>()) {
        round_trip::<1>(units)?;
        round_trip::<3>(units)?;
        round_trip::<4>(units)?;
        round_trip::<6>(units)?;
    }

    #[test]
    fn any_value_up_to_2_53_units_is_the_f64_its_text_is(units in 0..=F64_EXACT) {
        round_trip::<1>(units)?;
        round_trip::<3>(units)?;
        round_trip::<4>(units)?;
        round_trip::<6>(units)?;
    }
}

/// Two columns, in the order of its fields.
#[derive(Debug, Serialize, Deserialize)]
struct Ordered {
    first: u8,
    second: u8,
}

/// [`Ordered`]'s fields the other way round.
#[derive(Debug, Serialize, Deserialize)]
struct Reordered {
    second: u8,
    first: u8,
}

/// A row that is a record `T`.
#[derive(Debug)]
struct Row<T>(T);

impl<T: Serialize + Send + 'static> Record for Row<T> {
    fn file(&self) -> usize {
        0
    }

    fn write(&self, csv: &mut ::csv::Writer<File>) -> Result<(), ::csv::Error> {
        csv.serialize(&self.0)
    }
}

/// A row of the second file, which a record with a bug names in a writer of one.
#[derive(Debug)]
struct Second;

impl Record for Second {
    fn file(&self) -> usize {
        1
    }

    fn write(&self, _: &mut ::csv::Writer<File>) -> Result<(), ::csv::Error> {
        Ok(())
    }
}

/// Hands `row` to a writer of `files`, and waits until it has ended.
async fn handed<R: Record>(files: &[Option<FileSpec>], row: R) -> Result<(), CsvError> {
    let (rows, writer) = start("test rows", files).expect("started");
    rows.send(row).await.expect("taken");
    drop(rows);
    writer.join()
}

#[tokio::test]
async fn a_row_of_a_producer_without_a_file_is_left_out() {
    let row = Row(Ordered {
        first: 1,
        second: 2,
    });
    handed(&[None], row).await.expect("written");
}

#[tokio::test]
#[cfg(debug_assertions)]
#[should_panic(expected = "a row of file 1, which the writer has not: its files are 0..1")]
async fn a_row_of_a_file_past_the_writers_is_a_bug_the_tests_catch() {
    let dir = tempfile::tempdir().expect("a directory");
    let spec = FileSpec::new::<Ordered>(dir.path().join("rows.csv")).expect("a record");
    drop(handed(&[Some(spec)], Second).await);
}

/// The file a writer makes for `T` rows, with `row` written into it.
async fn written<T: Serialize + DeserializeOwned + Send + 'static>(row: T) -> String {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("rows.csv");
    let spec = FileSpec::new::<T>(path.clone()).expect("a record");
    let (rows, writer) = start("test rows", &[Some(spec)]).expect("started");
    rows.send(Row(row)).await.expect("taken");
    drop(rows);
    writer.join().expect("written");
    fs::read_to_string(path).expect("the file")
}

#[tokio::test]
async fn a_files_header_follows_its_records_fields_in_their_order_as_its_rows_do() {
    assert_eq!(
        written(Ordered {
            first: 1,
            second: 2
        })
        .await,
        "first,second\n1,2\n"
    );
    assert_eq!(
        written(Reordered {
            second: 2,
            first: 1
        })
        .await,
        "second,first\n2,1\n"
    );
}

#[test]
fn the_columns_are_the_fields_names_after_their_renames() {
    #[derive(Deserialize)]
    #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
    #[expect(dead_code, reason = "only its fields' names are read")]
    struct Renamed {
        t_s: u8,
        #[serde(rename = "who")]
        node: u8,
    }
    assert_eq!(columns::<Renamed>(), Ok(&["T_S", "who"][..]));
}

#[test]
fn a_record_that_is_not_a_struct_of_named_fields_names_no_columns() {
    #[derive(Deserialize)]
    #[expect(dead_code, reason = "only its shape is read")]
    struct Flattened {
        t_s: u8,
        #[serde(flatten)]
        rest: Ordered,
    }
    #[derive(Deserialize)]
    #[expect(dead_code, reason = "only its shape is read")]
    struct Unnamed(u8, u8);
    #[derive(Deserialize)]
    #[expect(dead_code, reason = "only its shape is read")]
    enum Kinds {
        One { first: u8 },
        Other { second: u8 },
    }
    for (case, refused, record) in [
        (
            "a flattened field",
            columns::<Flattened>(),
            type_name::<Flattened>(),
        ),
        (
            "unnamed fields",
            columns::<Unnamed>(),
            type_name::<Unnamed>(),
        ),
        ("an enum", columns::<Kinds>(), type_name::<Kinds>()),
        (
            "a map",
            columns::<BTreeMap<String, u8>>(),
            type_name::<BTreeMap<String, u8>>(),
        ),
        ("a number", columns::<u8>(), "u8"),
    ] {
        assert_eq!(refused, Err(NotAStruct(record)), "{case}");
    }
    assert_eq!(
        columns::<u8>().map_err(|e| e.to_string()),
        Err("u8 is not a struct of named fields: it names no columns".to_owned())
    );
}

#[test]
fn a_file_whose_record_names_no_columns_is_neither_made_nor_read() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("rows.csv");
    let made = FileSpec::new::<u8>(path.clone());
    assert_eq!(
        made.as_ref().map_err(CsvError::kind).err(),
        Some("rows-columns")
    );
    fs::write(&path, "first,second\n1,2\n").expect("written");
    let read = read(&path, |row: u8| Ok(Some(row)));
    assert_eq!(
        read.as_ref().map_err(ReadError::kind).err(),
        Some("measurements-columns"),
        "{read:?}"
    );
}
