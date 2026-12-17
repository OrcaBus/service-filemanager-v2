//! Runs the Query API as a Lambda function behind an API Gateway HTTP API.

use std::time::Duration;

use filemanager::{Store, router};

/// Answers API Gateway HTTP API events until Lambda stops the function.
pub(crate) async fn run<S: Store + Clone + 'static>(
    store: S,
    query_timeout: Duration,
) -> Result<(), lambda_http::Error> {
    lambda_http::run(router(store, query_timeout)).await
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::http::StatusCode;
    use filemanager::{Bucket, Error, KeyFilter, Page, Params, StorageClass};
    use http_body_util::BodyExt;
    use lambda_http::Request;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;

    #[derive(Clone, Default)]
    struct Recorder(Arc<Mutex<Vec<Params>>>);

    impl Recorder {
        fn calls(&self) -> Vec<Params> {
            self.0.lock().unwrap().clone()
        }
    }

    impl Store for Recorder {
        async fn page(&self, params: Params) -> Result<Page, Error> {
            self.0.lock().unwrap().push(params);
            Ok(Page {
                results: vec![],
                next_cursor: None,
            })
        }

        fn buckets(&self) -> Vec<Bucket> {
            Vec::new()
        }
    }

    fn event(path: &str, query: &str) -> Value {
        json!({
            "version": "2.0",
            "routeKey": "$default",
            "rawPath": path,
            "rawQueryString": query,
            "headers": {
                "accept": "application/json",
                "host": "api.example.com",
            },
            "requestContext": {
                "accountId": "123456789012",
                "apiId": "api",
                "domainName": "api.example.com",
                "domainPrefix": "api",
                "http": {
                    "method": "GET",
                    "path": path,
                    "protocol": "HTTP/1.1",
                    "sourceIp": "192.0.2.1",
                    "userAgent": "curl/8.0",
                },
                "requestId": "request",
                "routeKey": "$default",
                "stage": "$default",
                "time": "17/Dec/2026:00:00:00 +0000",
                "timeEpoch": 1_797_465_600_000_u64,
            },
            "isBase64Encoded": false,
        })
    }

    async fn call(store: Recorder, event: Value) -> (StatusCode, Value) {
        let request: Request = lambda_http::request::from_str(&event.to_string()).unwrap();
        let response = router(store, Duration::from_secs(25))
            .oneshot(request)
            .await
            .unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap())
    }

    #[tokio::test]
    async fn raw_query_params() {
        let mut event = event(
            "/api/v1/s3",
            "bucket=bucket-a&bucket=bucket-b&storageClass=GLACIER&storageClass=DEEP_ARCHIVE\
             &key=runs/100%25%20done/*.bam",
        );
        // API Gateway also sends the parameters decoded, with repeated values joined by commas.
        event["queryStringParameters"] = json!({
            "bucket": "bucket-a,bucket-b",
            "storageClass": "GLACIER,DEEP_ARCHIVE",
            "key": "runs/100% done/*.bam",
        });
        let store = Recorder::default();

        let (status, body) = call(store.clone(), event).await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, json!({"results": [], "nextCursor": null}));
        assert_eq!(
            store.calls(),
            [Params {
                buckets: vec!["bucket-a".into(), "bucket-b".into()],
                key: Some(KeyFilter::parse("runs/100% done/*.bam").unwrap()),
                storage_classes: vec![StorageClass::Glacier, StorageClass::DeepArchive],
                ..Params::default()
            }]
        );
    }

    #[tokio::test]
    async fn schema_routed_by_path() {
        let (status, body) = call(Recorder::default(), event("/schema/openapi.json", "")).await;

        assert_eq!(status, StatusCode::OK);
        assert!(body["paths"]["/api/v1/s3"].is_object(), "{body}");
    }

    #[tokio::test]
    async fn invalid_parameter_is_400() {
        let store = Recorder::default();

        let (status, body) = call(store.clone(), event("/api/v1/s3", "limit=0")).await;

        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["message"].is_string(), "{body}");
        assert!(store.calls().is_empty());
    }
}
