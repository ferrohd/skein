// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the files' columns.

use std::collections::BTreeMap;
use std::fs;

use super::*;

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
    fn write(&self, csv: &mut ::csv::Writer<File>) -> Result<(), ::csv::Error> {
        csv.serialize(&self.0)
    }
}

/// The file a writer makes for `T` rows, with `row` written into it.
async fn written<T: Serialize + DeserializeOwned + Send + 'static>(row: T) -> String {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("rows.csv");
    let spec = FileSpec::new::<T>(path.clone()).expect("a record");
    let (sink, writer) = start("test rows", &[Some(spec)]).expect("started");
    sink.send(0, Row(row)).await.expect("taken");
    drop(sink);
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
