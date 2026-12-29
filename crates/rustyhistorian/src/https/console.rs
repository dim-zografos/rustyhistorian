// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use axum::{
    Extension,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};

use super::{ApiError, config::Principal};

fn branded_page(template: &str) -> String {
    template.replace(
        "__BRAND_MARK__",
        include_str!("../../../../assets/brand/mark.svg"),
    )
}

pub(super) async fn page(
    Extension(principal): Extension<Arc<Principal>>,
) -> Result<Response, ApiError> {
    let view = if principal.can_operate() {
        "operations"
    } else if principal.can_manage_tags() {
        "registry"
    } else if principal.can_backup() {
        "backup"
    } else {
        return Err(ApiError::FORBIDDEN);
    };
    Ok(asset(
        "text/html; charset=utf-8",
        branded_page(include_str!("console/index.html")).replace("__VIEW__", view),
    ))
}

pub(super) async fn stylesheet(
    Extension(principal): Extension<Arc<Principal>>,
) -> Result<Response, ApiError> {
    authorize(&principal)?;
    Ok(asset(
        "text/css; charset=utf-8",
        include_str!("console/style.css"),
    ))
}

pub(super) async fn script(
    Extension(principal): Extension<Arc<Principal>>,
) -> Result<Response, ApiError> {
    authorize(&principal)?;
    Ok(asset(
        "text/javascript; charset=utf-8",
        include_str!("console/view.js"),
    ))
}

fn authorize(principal: &Principal) -> Result<(), ApiError> {
    if principal.can_operate() || principal.can_manage_tags() || principal.can_backup() {
        Ok(())
    } else {
        Err(ApiError::FORBIDDEN)
    }
}

fn asset(content_type: &'static str, body: impl IntoResponse) -> Response {
    let mut response = body.into_response();
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_TYPE, content_type),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'",
        ),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

fn history_asset(
    principal: &Principal,
    mime: &'static str,
    content: impl IntoResponse,
) -> Result<Response, ApiError> {
    if !matches!(principal.permission, super::config::Permission::Reader(_)) {
        return Err(ApiError::FORBIDDEN);
    }
    Ok(asset(mime, content))
}
pub(super) async fn history_page(
    Extension(principal): Extension<Arc<Principal>>,
) -> Result<Response, ApiError> {
    history_asset(
        &principal,
        "text/html; charset=utf-8",
        branded_page(include_str!("console/history.html")),
    )
}
pub(super) async fn history_css(
    Extension(principal): Extension<Arc<Principal>>,
) -> Result<Response, ApiError> {
    history_asset(
        &principal,
        "text/css; charset=utf-8",
        concat!(
            include_str!("console/style.css"),
            "\n",
            include_str!("console/history.css")
        ),
    )
}
pub(super) async fn history_js(
    Extension(principal): Extension<Arc<Principal>>,
) -> Result<Response, ApiError> {
    history_asset(
        &principal,
        "text/javascript; charset=utf-8",
        include_str!("console/history.js"),
    )
}
