// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use hyper::http::uri::PathAndQuery;
use proptest::prelude::*;

use super::*;

proptest! {
    /// Whatever `ApiPath` accepts is a path hyper reads as such, whole and without a query: the
    /// client builds its request from it without a fallible step.
    #[test]
    fn every_route_is_a_path_hyper_reads_whole(text in "[ -~]{0,24}") {
        let text: &'static str = text.leak();
        if let Ok(route) = ApiPath::try_from(text) {
            let parsed = text.parse::<PathAndQuery>();
            prop_assert!(parsed.is_ok(), "{route:?}: {parsed:?}");
            if let Ok(parsed) = parsed {
                prop_assert_eq!((parsed.path(), parsed.query()), (text, None));
            }
        }
    }

    /// Every text of `/` and path characters is a route.
    #[test]
    fn every_text_of_path_characters_is_a_route(text in "/[A-Za-z0-9._~!$&'()*+,;=:@/-]{0,24}") {
        let text: &'static str = text.leak();
        prop_assert_eq!(ApiPath::try_from(text).map(ApiPath::as_str), Ok(text));
    }
}
