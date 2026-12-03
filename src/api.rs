use std::{fmt, time::Duration};

use serde::Deserialize;
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

use crate::api_key::ApiKey;

const BASE_URL: &str = "https://www.namesilo.com/api";

#[derive(Deserialize, Debug, PartialEq, Eq)]
pub struct ListResponseRequest {
    pub ip: String,
}

#[derive(Deserialize, Debug, PartialEq, Eq)]
pub struct ListResponseRecord {
    pub record_id: String,
    #[serde(rename = "type")]
    pub type_: String,
    pub host: String,
    pub value: String,
    pub ttl: i32,
}

#[derive(Deserialize, Debug, PartialEq, Eq)]
pub struct ListResponseReply {
    pub code: i32,
    pub resource_record: Vec<ListResponseRecord>,
}

#[derive(Deserialize, Debug, PartialEq, Eq)]
pub struct ListResponse {
    pub request: ListResponseRequest,
    pub reply: ListResponseReply,
}

#[derive(Deserialize, Debug)]
pub struct UpdateResponseReply {
    pub code: i32,
}

#[derive(Deserialize, Debug)]
pub struct UpdateResponse {
    pub reply: UpdateResponseReply,
}

#[derive(Debug)]
pub enum Error {
    Http {
        context: &'static str,
        source: ureq::Error,
    },
    Json {
        context: &'static str,
        json: String,
        source: serde_json::Error,
    },
    Validation {
        context: &'static str,
        json: String,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http { context, source } => write!(f, "{context}: {source}"),
            Self::Json {
                context,
                json,
                source,
            } => write!(f, "{context}: {json}\n{source}"),
            Self::Validation { context, json } => write!(f, "{context}: {json}"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug)]
pub struct Api {
    agent: Agent,
    retry_attempts: usize,
    domain: String,
    key: ApiKey,
}

impl Api {
    pub fn new(key: ApiKey, domain: String) -> Self {
        Self::new_with_retry_attempts(key, domain, 5)
    }

    fn new_with_retry_attempts(key: ApiKey, domain: String, retry_attempts: usize) -> Self {
        Self {
            agent: configure_agent(),
            retry_attempts,
            key,
            domain,
        }
    }

    pub fn list(&self) -> Result<ListResponse, Error> {
        let list_response_json: String = retry(self.retry_attempts, || {
            self.agent
                .get(format!("{BASE_URL}/dnsListRecords"))
                .query_pairs([
                    ("version", "1"),
                    ("type", "json"),
                    ("key", &self.key.0),
                    ("domain", &self.domain),
                ])
                .call()
                .map_err(|source| Error::Http {
                    context: "Call to dnsListRecords failed",
                    source,
                })?
                .body_mut()
                .read_to_string()
                .map_err(|source| Error::Http {
                    context: "Reading dnsListRecords response failed",
                    source,
                })
        })?;
        let list_response: ListResponse =
            serde_json::from_str(&list_response_json).map_err(|source| Error::Json {
                context: "Parsing dnsListRecords response failed",
                json: list_response_json.clone(),
                source,
            })?;
        if list_response.reply.code != 300 {
            return Err(Error::Validation {
                context: "Bad response from dnsListRecords operation",
                json: list_response_json,
            });
        }
        Ok(list_response)
    }

    pub fn update(&self, record: &ListResponseRecord, ip: &str) -> Result<(), Error> {
        let update_response_json: String = retry(self.retry_attempts, || {
            self.agent
                .get(format!("{BASE_URL}/dnsUpdateRecord"))
                .query_pairs([
                    ("version", "1"),
                    ("type", "json"),
                    ("key", &self.key.0),
                    ("domain", &self.domain),
                    ("rrid", &record.record_id),
                    ("rrhost", &record.host),
                    ("rrvalue", ip),
                    ("rrttl", &record.ttl.to_string()),
                ])
                .call()
                .map_err(|source| Error::Http {
                    context: "Call to dnsUpdateRecord failed",
                    source,
                })?
                .body_mut()
                .read_to_string()
                .map_err(|source| Error::Http {
                    context: "Reading dnsUpdateRecord response failed",
                    source,
                })
        })?;
        let update_response: UpdateResponse =
            serde_json::from_str(&update_response_json).map_err(|source| Error::Json {
                context: "Parsing dnsUpdateRecord response failed",
                json: update_response_json.clone(),
                source,
            })?;
        if update_response.reply.code != 300 {
            return Err(Error::Validation {
                context: "Bad response from dnsUpdateRecord operation",
                json: update_response_json,
            });
        }
        Ok(())
    }
}

fn configure_agent() -> Agent {
    Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .tls_config(
            TlsConfig::builder()
                // requires the native-tls feature
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

fn retry<T, F, E>(attempts: usize, f: F) -> Result<T, E>
where
    F: Fn() -> Result<T, E>,
    E: std::error::Error,
{
    retry::retry_with_index(
        retry::delay::Exponential::from_millis(1_000).take(attempts),
        |attempt| {
            f().map_err(|e| {
                println!("Error on attempt {attempt}: {e:?}");
                e
            })
        },
    )
    .map_err(|e| e.error)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod error_fmt {
        use super::*;

        #[test]
        fn handles_http_error() {
            let error = Error::Http {
                context: "test context",
                source: ureq::Error::StatusCode(400),
            };

            let result = format!("{error}");

            assert_eq!(result, "test context: http status: 400");
        }

        #[test]
        fn handles_json_error() {
            let error = Error::Json {
                context: "test context",
                json: "test json".to_string(),
                source: serde_json::from_str::<u32>("invalid").unwrap_err(),
            };

            let result = format!("{error}");

            assert_eq!(
                result,
                "test context: test json\nexpected value at line 1 column 1"
            );
        }

        #[test]
        fn handles_validation_error() {
            let error = Error::Validation {
                context: "test context",
                json: "test json".to_string(),
            };

            let result = format!("{error}");

            assert_eq!(result, "test context: test json");
        }
    }

    mod new {
        use super::*;

        #[test]
        fn has_expected_config() {
            let api = Api::new(
                ApiKey("test api key".to_string()),
                "test domain".to_string(),
            );

            assert_eq!(api.retry_attempts, 5);

            let config = api.agent.config();
            assert_eq!(config.timeouts().global, Some(Duration::from_secs(5)));
            assert_eq!(config.tls_config().provider(), TlsProvider::NativeTls);
            assert!(matches!(
                config.tls_config().root_certs(),
                RootCerts::PlatformVerifier
            ));
        }
    }

    fn get_api() -> Api {
        Api::new_with_retry_attempts(
            ApiKey("test api key".to_string()),
            "test domain".to_string(),
            0,
        )
    }

    #[cfg(feature = "_test")]
    mod list {
        use super::*;

        #[test]
        fn returns_http_error_if_request_fails() {
            let api = get_api();
            // No handler configured - request will fail.
            assert!(matches!(
                api.list().unwrap_err(),
                Error::Http {
                    context: "Call to dnsListRecords failed",
                    source: _
                }
            ));
        }

        #[test]
        fn returns_http_error_if_response_fails() {
            let api = get_api();
            ureq::unversioned::transport::set_handler(
                "https://www.namesilo.com/api/dnsListRecords?version=1&type=json&key=test%20api%20key&domain=test%20domain",
                200,
                &[],
                &[0xc3, 0x28], // Invalid UTF-8 to cause parsing error.
            );

            assert!(matches!(
                api.list().unwrap_err(),
                Error::Http {
                    context: "Reading dnsListRecords response failed",
                    source: _
                }
            ));
        }

        #[test]
        fn returns_json_error_if_json_parsing_fails() {
            let api = get_api();
            ureq::unversioned::transport::set_handler(
                "https://www.namesilo.com/api/dnsListRecords?version=1&type=json&key=test%20api%20key&domain=test%20domain",
                200,
                &[],
                &[],
            );

            assert!(matches!(
                api.list().unwrap_err(),
                Error::Json {
                    context: "Parsing dnsListRecords response failed",
                    json: _,
                    source: _
                }
            ));
        }

        #[test]
        fn returns_validation_error_if_response_code_is_not_300() {
            let api = get_api();
            ureq::unversioned::transport::set_handler(
                "https://www.namesilo.com/api/dnsListRecords?version=1&type=json&key=test%20api%20key&domain=test%20domain",
                200,
                &[],
                br#"{
                    "request": { "ip": "" },
                    "reply": { "code": 400, "resource_record": [] }
                }"#,
            );

            assert!(matches!(
                api.list().unwrap_err(),
                Error::Validation {
                    context: "Bad response from dnsListRecords operation",
                    json: _,
                }
            ));
        }

        #[test]
        fn returns_valid_response() {
            let api = get_api();
            ureq::unversioned::transport::set_handler(
                "https://www.namesilo.com/api/dnsListRecords?version=1&type=json&key=test%20api%20key&domain=test%20domain",
                200,
                &[],
                br#"{
                    "request": { "ip": "10.0.0.1" },
                    "reply": { "code": 300, "resource_record": [{
                        "record_id": "test id",
                        "type": "A",
                        "host": "dyn",
                        "value": "10.0.0.2",
                        "ttl": 1000
                    }] }
                }"#,
            );

            let result = api.list().unwrap();

            assert_eq!(
                result,
                ListResponse {
                    request: ListResponseRequest {
                        ip: "10.0.0.1".to_string()
                    },
                    reply: ListResponseReply {
                        code: 300,
                        resource_record: vec!(ListResponseRecord {
                            record_id: "test id".to_string(),
                            type_: "A".to_string(),
                            host: "dyn".to_string(),
                            value: "10.0.0.2".to_string(),
                            ttl: 1000,
                        })
                    },
                }
            );
        }
    }

    #[cfg(feature = "_test")]
    mod update {
        use super::*;

        fn get_record() -> ListResponseRecord {
            ListResponseRecord {
                record_id: "test id".to_string(),
                type_: "A".to_string(),
                host: "dyn".to_string(),
                value: "10.0.0.2".to_string(),
                ttl: 1000,
            }
        }

        #[test]
        fn returns_http_error_if_request_fails() {
            let api = get_api();
            // No handler configured - request will fail.
            assert!(matches!(
                api.update(&get_record(), "10.0.0.1").unwrap_err(),
                Error::Http {
                    context: "Call to dnsUpdateRecord failed",
                    source: _
                }
            ));
        }

        #[test]
        fn returns_http_error_if_response_fails() {
            let api = get_api();
            ureq::unversioned::transport::set_handler(
                "https://www.namesilo.com/api/dnsUpdateRecord?version=1&type=json&key=test%20api%20key&domain=test%20domain&rrid=test%20id&rrhost=dyn&rrvalue=10.0.0.1&rrttl=1000",
                200,
                &[],
                &[0xc3, 0x28], // Invalid UTF-8 to cause parsing error.
            );

            assert!(matches!(
                api.update(&get_record(), "10.0.0.1").unwrap_err(),
                Error::Http {
                    context: "Reading dnsUpdateRecord response failed",
                    source: _
                }
            ));
        }

        #[test]
        fn returns_json_error_if_json_parsing_fails() {
            let api = get_api();
            ureq::unversioned::transport::set_handler(
                "https://www.namesilo.com/api/dnsUpdateRecord?version=1&type=json&key=test%20api%20key&domain=test%20domain&rrid=test%20id&rrhost=dyn&rrvalue=10.0.0.1&rrttl=1000",
                200,
                &[],
                &[],
            );

            assert!(matches!(
                api.update(&get_record(), "10.0.0.1").unwrap_err(),
                Error::Json {
                    context: "Parsing dnsUpdateRecord response failed",
                    json: _,
                    source: _
                }
            ));
        }

        #[test]
        fn returns_validation_error_if_response_code_is_not_300() {
            let api = get_api();
            ureq::unversioned::transport::set_handler(
                "https://www.namesilo.com/api/dnsUpdateRecord?version=1&type=json&key=test%20api%20key&domain=test%20domain&rrid=test%20id&rrhost=dyn&rrvalue=10.0.0.1&rrttl=1000",
                200,
                &[],
                br#"{ "reply": { "code": 400 } }"#,
            );

            assert!(matches!(
                api.update(&get_record(), "10.0.0.1").unwrap_err(),
                Error::Validation {
                    context: "Bad response from dnsUpdateRecord operation",
                    json: _,
                }
            ));
        }

        #[test]
        fn returns_valid_response() {
            let api = get_api();
            ureq::unversioned::transport::set_handler(
                "https://www.namesilo.com/api/dnsUpdateRecord?version=1&type=json&key=test%20api%20key&domain=test%20domain&rrid=test%20id&rrhost=dyn&rrvalue=10.0.0.1&rrttl=1000",
                200,
                &[],
                br#"{ "reply": { "code": 300 } }"#,
            );

            api.update(&get_record(), "10.0.0.1").unwrap();
        }
    }
}
