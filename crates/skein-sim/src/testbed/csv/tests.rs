// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the files' values and columns.

use std::collections::BTreeMap;
use std::fs;

use proptest::prelude::*;
use rstest::rstest;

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

#[rstest]
// The text each column's own type wrote for the value before #472, from 0 to the largest it held:
// `RunTime`, `Percent`, `Kilos` and `Hundreds`, as recorded from them at 858f48b.
#[case::a_time_of_0(field::<6>(0_u64), "0.000000")]
#[case::a_time_of_1_us(field::<6>(1_u64), "0.000001")]
#[case::a_time_under_1_s(field::<6>(999_999_u64), "0.999999")]
#[case::a_time_of_1_s(field::<6>(1_000_000_u64), "1.000000")]
#[case::a_time(field::<6>(12_345_678_u64), "12.345678")]
#[case::the_latest_time(field::<6>(u64::MAX), "18446744073709.551615")]
#[case::a_share_of_0(field::<4>(0_u64), "0.0000")]
#[case::a_share_of_1_us(field::<4>(1_u64), "0.0001")]
#[case::a_share_under_1_percent(field::<4>(9_999_u64), "0.9999")]
#[case::a_share_of_1_percent(field::<4>(10_000_u64), "1.0000")]
#[case::a_share(field::<4>(2176_u64), "0.2176")]
#[case::the_largest_share(field::<4>(u64::MAX), "1844674407370955.1615")]
#[case::a_throughput_of_0(field::<3>(0_u32), "0.000")]
#[case::a_throughput_of_1_kbit_s(field::<3>(1_u32), "0.001")]
#[case::a_throughput_under_1_mb_s(field::<3>(999_u32), "0.999")]
#[case::a_throughput_of_1_mb_s(field::<3>(1000_u32), "1.000")]
#[case::a_throughput(field::<3>(61_616_u32), "61.616")]
#[case::the_largest_throughput(field::<3>(u32::MAX), "4294967.295")]
#[case::a_bitrate_of_0(field::<1>(0_u32), "0.0")]
#[case::a_bitrate_under_1_mb_s(field::<1>(9_u32), "0.9")]
#[case::a_bitrate_of_1_mb_s(field::<1>(10_u32), "1.0")]
#[case::a_bitrate(field::<1>(1440_u32), "144.0")]
#[case::the_largest_bitrate(field::<1>(u32::MAX), "429496729.5")]
fn each_value_is_written_as_its_column_wrote_it_before_one_type_wrote_them_all(
    #[case] text: String,
    #[case] before: &str,
) {
    assert_eq!(text, before);
}

#[rstest]
#[case::a_nanosecond(Duration::from_nanos(1), "0.000000", Duration::ZERO)]
#[case::just_under_2_us(Duration::from_nanos(1_999), "0.000001", Duration::from_micros(1))]
#[case::a_time_to_the_us(
    Duration::from_micros(12_345_678),
    "12.345678",
    Duration::from_micros(12_345_678)
)]
// Before #472, 18446744073709551615.999999: no run lasts 584 942 years.
#[case::beyond_u64_max_us(
    Duration::MAX,
    "18446744073709.551615",
    Duration::from_micros(u64::MAX)
)]
fn a_time_is_written_to_the_microsecond_below_it_and_read_back_as_that(
    #[case] time: Duration,
    #[case] text: &str,
    #[case] read: Duration,
) {
    let written = RunTime::of(time);
    assert_eq!(written.to_string(), text);
    assert_eq!(written.duration(), read);
}

#[rstest]
#[case::none(Duration::ZERO, 0, 0)]
#[case::just_under_2_us(Duration::from_nanos(1_999), 0, 1)]
#[case::just_under_2_ms(Duration::from_micros(1_999), 1, 1_999)]
#[case::beyond_a_u64(Duration::MAX, u64::MAX, u64::MAX)]
fn a_duration_in_whole_units_is_those_below_it_up_to_a_u64(
    #[case] duration: Duration,
    #[case] ms: u64,
    #[case] us: u64,
) {
    assert_eq!((millis(duration), micros(duration)), (ms, us));
}

/// `text`, refused as a number of `D` decimals.
fn refused<const D: usize>(text: &str) -> Result<Fixed<D>, FixedError> {
    Err(FixedError {
        text: text.to_owned(),
        decimals: D,
    })
}

/// What the texts of a number of some decimals are made from.
struct Texts {
    /// The number of decimals.
    decimals: usize,
    /// 1, with that many decimals.
    one: String,
    /// The largest value, one unit more.
    beyond: String,
}

impl Texts {
    /// The texts of a number of `D` decimals.
    fn of<const D: usize>() -> Self {
        let one = format!("1.{}", "0".repeat(D));
        let largest = field::<D>(u64::MAX);
        // u64::MAX, 18446744073709551615, ends in 5: one unit more.
        let beyond = format!("{}6", largest.strip_suffix('5').expect("a 5"));
        Self {
            decimals: D,
            one,
            beyond,
        }
    }
}

/// That the text `text` makes of [`Texts::of`] `D` is refused as a number of `D` decimals.
fn refused_with<const D: usize>(text: fn(&Texts) -> String) {
    let text = text(&Texts::of::<D>());
    assert_eq!(text.parse::<Fixed<D>>(), refused::<D>(&text), "{D}");
}

#[rstest]
#[case::a_plus_sign(|Texts { one, .. }: &Texts| format!("+{one}"))]
#[case::a_minus_sign(|Texts { one, .. }: &Texts| format!("-{one}"))]
#[case::an_exponent(|Texts { one, .. }: &Texts| format!("{one}e0"))]
#[case::an_exponent_alone(|Texts { decimals, .. }: &Texts| format!("1e{decimals}"))]
#[case::a_decimal_too_many(|Texts { one, .. }: &Texts| format!("{one}0"))]
#[case::a_decimal_too_few(
    |Texts { one, .. }: &Texts| one.strip_suffix('0').expect("a 0").to_owned()
)]
#[case::no_point(|Texts { one, .. }: &Texts| one.replace('.', ""))]
#[case::a_comma(|Texts { one, .. }: &Texts| one.replace('.', ","))]
#[case::a_second_point(|Texts { one, .. }: &Texts| format!("{one}.0"))]
#[case::no_whole_part(|Texts { one, .. }: &Texts| one.replace("1.", "."))]
#[case::a_space_before(|Texts { one, .. }: &Texts| format!(" {one}"))]
#[case::a_space_after(|Texts { one, .. }: &Texts| format!("{one} "))]
#[case::a_digit_of_another_script(|Texts { one, .. }: &Texts| one.replace('1', "١"))]
#[case::infinity(|_: &Texts| "inf".to_owned())]
#[case::not_a_number(|_: &Texts| "NaN".to_owned())]
#[case::nothing(|_: &Texts| String::new())]
#[case::a_unit_beyond_a_u64(|Texts { beyond, .. }: &Texts| beyond.clone())]
#[case::a_whole_part_beyond_a_u64(
    |Texts { decimals, .. }: &Texts| format!("18446744073709551616.{}", "0".repeat(*decimals))
)]
fn a_text_that_is_not_digits_a_point_and_its_decimals_is_refused_with_any_decimals(
    #[case] text: fn(&Texts) -> String,
) {
    refused_with::<1>(text);
    refused_with::<3>(text);
    refused_with::<4>(text);
    refused_with::<6>(text);
}

/// That 1 and the largest value of `D` decimals are read as they are written.
fn read_back<const D: usize>() {
    let Texts { one, .. } = Texts::of::<D>();
    let ten_to_d: u64 = one.replace('.', "").parse().expect("10 to the D");
    assert_eq!(one.parse(), Ok(Fixed::<D>::from(ten_to_d)), "{D}");
    let largest = field::<D>(u64::MAX);
    assert_eq!(largest.parse(), Ok(Fixed::<D>::from(u64::MAX)), "{D}");
}

#[test]
fn one_and_the_largest_value_are_read_with_any_decimals() {
    read_back::<1>();
    read_back::<3>();
    read_back::<4>();
    read_back::<6>();
}

#[test]
fn a_refused_text_says_how_many_decimals_a_number_has() {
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

/// A record with a flattened field.
#[derive(Deserialize)]
#[expect(dead_code, reason = "only its shape is read")]
struct Flattened {
    t_s: u8,
    #[serde(flatten)]
    rest: Ordered,
}

/// A record of unnamed fields.
#[derive(Deserialize)]
#[expect(dead_code, reason = "only its shape is read")]
struct Unnamed(u8, u8);

/// A record that is an enum.
#[derive(Deserialize)]
#[expect(dead_code, reason = "only its shape is read")]
enum Kinds {
    One { first: u8 },
    Other { second: u8 },
}

#[rstest]
#[case::a_flattened_field(columns::<Flattened>(), type_name::<Flattened>())]
#[case::unnamed_fields(columns::<Unnamed>(), type_name::<Unnamed>())]
#[case::an_enum(columns::<Kinds>(), type_name::<Kinds>())]
#[case::a_map(columns::<BTreeMap<String, u8>>(), type_name::<BTreeMap<String, u8>>())]
#[case::a_number(columns::<u8>(), "u8")]
fn a_record_that_is_not_a_struct_of_named_fields_names_no_columns(
    #[case] refused: Result<&[&str], NotAStruct>,
    #[case] record: &'static str,
) {
    assert_eq!(refused, Err(NotAStruct(record)));
}

#[test]
fn a_record_that_names_no_columns_is_named_in_its_refusal() {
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
