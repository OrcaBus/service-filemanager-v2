//! The Query API HTTP routes.

use std::error::Error as _;
use std::time::Duration;

use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use utoipa::{OpenApi, ToSchema};
use utoipa_swagger_ui::SwaggerUi;

use crate::{Bucket, Error, Page, Params, Store};

#[derive(OpenApi)]
#[openapi(
    info(
        description = "The filemanager Query API, search, list and filter the current objects in S3 \
                       across buckets and accounts."
    ),
    paths(list, list_buckets)
)]
struct ApiDoc;

/// The Query API routes which reads pages from `store`. A page that takes longer than
/// `query_timeout` is a 504, and the store's query is dropped.
pub fn router<S: Store + Clone + 'static>(store: S, query_timeout: Duration) -> Router {
    Router::new()
        .route("/api/v1/s3", get(list::<S>))
        .route("/api/v1/buckets", get(list_buckets::<S>))
        .fallback(not_found)
        .with_state(AppState {
            store,
            query_timeout,
        })
        .merge(SwaggerUi::new("/schema/swagger-ui").url("/schema/openapi.json", ApiDoc::openapi()))
}

/// List the current objects that match the parameters.
#[utoipa::path(
    get,
    path = "/api/v1/s3",
    params(Params),
    responses(
        (status = 200, description = "A page of current objects", body = Page),
        (status = 400, description = "The parameters are invalid", body = ErrorBody),
        (status = 502, description = "Reading a bucket failed", body = ErrorBody),
        (status = 504, description = "The query took too long", body = ErrorBody),
    )
)]
async fn list<S: Store>(
    State(state): State<AppState<S>>,
    RawQuery(query): RawQuery,
) -> Result<Json<Page>, Error> {
    let params = Params::from_query(query.as_deref().unwrap_or_default())?;
    let page = tokio::time::timeout(state.query_timeout, state.store.page(params))
        .await
        .map_err(|_| Error::Timeout(state.query_timeout))??;
    Ok(Json(page))
}

/// List the buckets the filemanager knows about.
#[utoipa::path(
    get,
    path = "/api/v1/buckets",
    responses(
        (status = 200, description = "All buckets the Query API knows about sorted by name", body = BucketList),
    )
)]
async fn list_buckets<S: Store>(State(state): State<AppState<S>>) -> Json<BucketList> {
    Json(BucketList {
        results: state.store.buckets(),
    })
}

/// The buckets the filemanager knows about.
#[derive(Serialize, ToSchema)]
struct BucketList {
    /// The buckets, sorted by name.
    results: Vec<Bucket>,
}

/// The routes' state.
#[derive(Clone)]
struct AppState<S> {
    store: S,
    query_timeout: Duration,
}

async fn not_found() -> Response {
    error_response(StatusCode::NOT_FOUND, "not found".to_string())
}

/// The body of an error response.
#[derive(Serialize, ToSchema)]
struct ErrorBody {
    message: String,
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Error::InvalidParams(_) => StatusCode::BAD_REQUEST,
            // The storage the API reads from failed rather than the request.
            Error::Query { .. } => StatusCode::BAD_GATEWAY,
            Error::Timeout(_) => StatusCode::GATEWAY_TIMEOUT,
            Error::Setup(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        if status.is_server_error() {
            tracing::error!(status = status.as_u16(), error = %causes(&self), "request failed");
        }
        error_response(status, self.to_string())
    }
}

fn error_response(status: StatusCode, message: String) -> Response {
    (status, Json(ErrorBody { message })).into_response()
}

/// Get the error causes and each of its sources.
fn causes(error: &Error) -> String {
    let mut causes = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        causes.push_str(": ");
        causes.push_str(&cause.to_string());
        source = cause.source();
    }
    causes
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::store::duckdb::tests::{Inventory, store, version};
    use crate::{Bucket, DuckDbStore, StorageClass};

    async fn get(router: Router, uri: &str) -> (StatusCode, Value) {
        let response = router
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap())
    }

    /// A query timeout no test page reaches.
    const TIMEOUT: Duration = Duration::from_secs(25);

    /// A store whose pages never finish.
    #[derive(Clone)]
    struct Stuck;

    impl Store for Stuck {
        async fn page(&self, _: Params) -> Result<Page, Error> {
            std::future::pending().await
        }

        fn buckets(&self) -> Vec<Bucket> {
            Vec::new()
        }
    }

    fn is_error(body: &Value) -> bool {
        body.as_object()
            .is_some_and(|body| body.len() == 1 && body["message"].is_string())
    }

    #[tokio::test]
    async fn lists_page_json() {
        let db = Inventory::oldest_first([version("bucket-a", "a.bam")
            .id("v1")
            .size(12)
            .modified("2026-01-02T03:04:05Z")
            .e_tag("abc")
            .class(StorageClass::Glacier)]);

        let (status, body) = get(router(store(db, &[]), TIMEOUT), "/api/v1/s3").await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            json!({
                "results": [{
                    "bucket": "bucket-a",
                    "key": "a.bam",
                    "versionId": "v1",
                    "size": 12,
                    "lastModified": "2026-01-02T03:04:05Z",
                    "eTag": "abc",
                    "storageClass": "GLACIER",
                    "isArchived": true,
                    "checksumAlgorithm": "CRC64NVME",
                }],
                "nextCursor": null,
            })
        );
    }

    #[tokio::test]
    async fn parameters_call_store() {
        let db = Inventory::oldest_first([
            version("bucket-a", "runs/a.bam"),
            version("bucket-a", "runs/b.bam"),
            version("bucket-a", "other/c.bam"),
        ]);
        let router = router(store(db, &[]), TIMEOUT);

        let (_, first) = get(router.clone(), "/api/v1/s3?key=runs/*&limit=1").await;
        let cursor = first["nextCursor"].as_str().unwrap();
        let (_, second) = get(
            router,
            &format!("/api/v1/s3?key=runs/*&limit=1&cursor={cursor}"),
        )
        .await;

        assert_eq!(first["results"][0]["key"], "runs/a.bam");
        assert_eq!(second["results"][0]["key"], "runs/b.bam");
        assert_eq!(second["nextCursor"], Value::Null);
    }

    #[tokio::test]
    async fn bad_parameters_are_400() {
        let db = Inventory::oldest_first([version("bucket-a", "a.bam")]);
        let router = router(store(db, &[]), TIMEOUT);

        for uri in [
            "/api/v1/s3?limit=0",
            "/api/v1/s3?bucket=bucket-z",
            "/api/v1/s3?nope=1",
        ] {
            let (status, body) = get(router.clone(), uri).await;

            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
            assert!(is_error(&body), "{uri}: {body}");
        }
    }

    #[tokio::test]
    async fn lists_buckets() {
        let db = Inventory::oldest_first([version("bucket-a", "a.bam")]);
        // Listing buckets doesn't read their tables, so bucket-b's can be missing.
        let tables = vec![
            (
                Bucket {
                    name: "bucket-b".into(),
                    account: "210987654321".into(),
                    archive_tiers: true,
                },
                "missing".into(),
            ),
            (
                Bucket {
                    name: "bucket-a".into(),
                    account: "123456789012".into(),
                    archive_tiers: false,
                },
                db.tables[0].sql.clone(),
            ),
        ];
        let store = DuckDbStore::with_tables(db.conn, tables);

        let (status, body) = get(router(store, TIMEOUT), "/api/v1/buckets").await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            json!({
                "results": [
                    {"bucket": "bucket-a", "account": "123456789012", "archiveTiers": false},
                    {"bucket": "bucket-b", "account": "210987654321", "archiveTiers": true},
                ],
            })
        );
    }

    #[tokio::test]
    async fn openapi_describes_buckets_route() {
        let db = Inventory::oldest_first([version("bucket-a", "a.bam")]);

        let (_, doc) = get(router(store(db, &[]), TIMEOUT), "/schema/openapi.json").await;

        let properties = doc["components"]["schemas"]["Bucket"]["properties"]
            .as_object()
            .unwrap();
        let mut names: Vec<&str> = properties.keys().map(String::as_str).collect();
        names.sort();

        assert!(doc["paths"]["/api/v1/buckets"]["get"]["responses"]["200"].is_object());
        assert_eq!(names, ["account", "archiveTiers", "bucket"]);
    }

    #[tokio::test]
    async fn failed_bucket_is_502() {
        let db = Inventory::oldest_first([version("bucket-a", "a.bam")]);
        let broken = Bucket {
            name: "bucket-b".into(),
            account: "123456789012".into(),
            archive_tiers: false,
        };
        let store = DuckDbStore::with_tables(db.conn, vec![(broken, "missing".into())]);

        let (status, body) = get(router(store, TIMEOUT), "/api/v1/s3").await;

        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(is_error(&body), "{body}");
    }

    #[tokio::test(start_paused = true)]
    async fn slow_page_is_504() {
        let (status, body) = get(router(Stuck, TIMEOUT), "/api/v1/s3").await;

        assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
        assert!(is_error(&body), "{body}");
    }

    #[tokio::test]
    async fn openapi_describes_list_route() {
        let db = Inventory::oldest_first([version("bucket-a", "a.bam")]);

        let (status, doc) = get(router(store(db, &[]), TIMEOUT), "/schema/openapi.json").await;
        let operation = &doc["paths"]["/api/v1/s3"]["get"];
        let parameters = operation["parameters"].as_array().unwrap();
        let mut names: Vec<&str> = parameters
            .iter()
            .map(|parameter| parameter["name"].as_str().unwrap())
            .collect();
        names.sort();

        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            names,
            [
                "bucket",
                "cursor",
                "key",
                "limit",
                "maxSize",
                "minSize",
                "modifiedAfter",
                "modifiedBefore",
                "storageClass",
            ]
        );
        assert!(
            parameters
                .iter()
                .all(|parameter| parameter["in"] == "query")
        );
        assert_eq!(doc["info"]["title"], "filemanager");
        assert!(doc["info"]["description"].is_string());
        for status in ["200", "400", "502", "504"] {
            assert!(operation["responses"][status].is_object(), "{status}");
        }
        let schemas = &doc["components"]["schemas"];
        for schema in ["Page", "Record", "StorageClass"] {
            assert!(schemas[schema].is_object(), "{schema}");
        }
        assert!(
            schemas["StorageClass"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("DEEP_ARCHIVE"))
        );
    }

    #[tokio::test]
    async fn swagger_ui_served() {
        let db = Inventory::oldest_first([version("bucket-a", "a.bam")]);

        let response = router(store(db, &[]), TIMEOUT)
            .oneshot(
                Request::get("/schema/swagger-ui/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let content_type = response.headers()["content-type"].to_str().unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert!(content_type.starts_with("text/html"), "{content_type}");
    }

    #[tokio::test]
    async fn unknown_routes_are_json_404() {
        let db = Inventory::oldest_first([version("bucket-a", "a.bam")]);

        let (status, body) = get(router(store(db, &[]), TIMEOUT), "/api/v1/nope").await;

        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(is_error(&body), "{body}");
    }
}
