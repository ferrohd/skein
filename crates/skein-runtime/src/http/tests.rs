// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use hyper::Uri;
use proptest::prelude::*;

use super::*;

proptest! {
    /// Whatever `ApiPath` accepts, `Uri::from_static`, which the client's request takes its route
    /// with, reads as a path alone, whole: no scheme, authority or query, and no panic.
    #[test]
    fn every_route_is_a_uri_of_its_path_alone(text in "[ -~]{0,24}") {
        let text: &'static str = text.leak();
        if let Ok(route) = ApiPath::try_from(text) {
            let uri = Uri::from_static(route.as_str());
            prop_assert_eq!(
                (uri.scheme(), uri.authority(), uri.path(), uri.query()),
                (None, None, text, None)
            );
        }
    }

    /// Every text of `/` and path characters is a route.
    #[test]
    fn every_text_of_path_characters_is_a_route(text in "/[A-Za-z0-9._~!$&'()*+,;=:@/-]{0,24}") {
        let text: &'static str = text.leak();
        prop_assert_eq!(ApiPath::try_from(text).map(ApiPath::as_str), Ok(text));
    }
}
