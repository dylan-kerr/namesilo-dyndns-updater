use crate::{
    api::{Api, ListResponse, ListResponseRecord},
    config::Config,
};

mod api;
mod api_key;
mod config;
#[cfg(test)]
mod test_helpers;

fn find_matching_record<'a>(
    list_response: &'a ListResponse,
    subdomain: &str,
) -> Result<&'a ListResponseRecord, String> {
    list_response
        .reply
        .resource_record
        .iter()
        .find(|&r| r.type_ == "A" && r.host == subdomain)
        .ok_or_else(|| "No matching record in API response".to_string())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let api = Api::new(config.api_key, config.domain);

    let list_response = api.list()?;

    let matching_record = find_matching_record(&list_response, &config.subdomain)?;

    if list_response.request.ip == matching_record.value {
        println!("IP address unchanged, exiting");
        return Ok(());
    }
    println!(
        "Namesilo has {}, current IP is {}. Updating Namesilo...",
        matching_record.value, list_response.request.ip
    );

    api.update(matching_record, &list_response.request.ip)?;

    println!("Successfully updated Namesilo");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    mod find_matching_record {
        use super::*;

        #[test]
        fn returns_ok_matching_record() {
            let subdomain = "test subdomain";
            let list_response = ListResponse {
                request: api::ListResponseRequest { ip: String::new() },
                reply: api::ListResponseReply {
                    code: 300,
                    resource_record: vec![
                        ListResponseRecord {
                            record_id: "wrong type id".to_string(),
                            type_: "CNAME".to_string(),
                            host: subdomain.to_string(),
                            value: "test value".to_string(),
                            ttl: 1000,
                        },
                        ListResponseRecord {
                            record_id: "wrong host id".to_string(),
                            type_: "A".to_string(),
                            host: "www".to_string(),
                            value: "test value".to_string(),
                            ttl: 1000,
                        },
                        ListResponseRecord {
                            record_id: "matching id".to_string(),
                            type_: "A".to_string(),
                            host: subdomain.to_string(),
                            value: "test value".to_string(),
                            ttl: 1000,
                        },
                    ],
                },
            };

            let actual = find_matching_record(&list_response, subdomain).unwrap();

            assert_eq!(actual.record_id, "matching id");
        }

        #[test]
        fn returns_err_if_no_matching_record() {
            let subdomain = "test subdomain";
            let list_response = ListResponse {
                request: api::ListResponseRequest { ip: String::new() },
                reply: api::ListResponseReply {
                    code: 300,
                    resource_record: vec![
                        ListResponseRecord {
                            record_id: "wrong type id".to_string(),
                            type_: "CNAME".to_string(),
                            host: subdomain.to_string(),
                            value: "test value".to_string(),
                            ttl: 1000,
                        },
                        ListResponseRecord {
                            record_id: "wrong host id".to_string(),
                            type_: "A".to_string(),
                            host: "www".to_string(),
                            value: "test value".to_string(),
                            ttl: 1000,
                        },
                    ],
                },
            };

            assert!(find_matching_record(&list_response, subdomain).is_err());
        }

        #[test]
        fn handles_empty_list() {
            let subdomain = "test subdomain";
            let list_response = ListResponse {
                request: api::ListResponseRequest { ip: String::new() },
                reply: api::ListResponseReply {
                    code: 300,
                    resource_record: vec![],
                },
            };

            assert!(find_matching_record(&list_response, subdomain).is_err());
        }
    }

    #[cfg(feature = "_test")]
    mod main {
        use super::*;
        use crate::test_helpers::run_env_var_test;
        use std::env;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        fn run_test_scenario(api_ip: &str, update_expected: bool) {
            run_env_var_test(|| {
                unsafe {
                    env::set_var("DOMAIN", "test domain");
                    env::set_var("SUBDOMAIN", "test subdomain");
                    env::remove_var("CREDENTIALS_DIRECTORY");
                    env::set_var("API_KEY", "test api key");
                }

                ureq::unversioned::transport::set_handler(
                    "https://www.namesilo.com/api/dnsListRecords?version=1&type=json&key=test%20api%20key&domain=test%20domain",
                    200,
                    &[],
                    format!(
                        r#"{{
                        "request": {{ "ip": "10.0.0.1" }},
                        "reply": {{ "code": 300, "resource_record": [{{
                            "record_id": "test id",
                            "type": "A",
                            "host": "test subdomain",
                            "value": "{api_ip}",
                            "ttl": 1000
                        }}] }}
                    }}"#
                    )
                    .as_bytes(),
                );
                let update_called = Arc::new(AtomicBool::new(false));
                let update_called_clone = update_called.clone();
                ureq::unversioned::transport::set_handler_cb(
                    "https://www.namesilo.com/api/dnsUpdateRecord?version=1&type=json&key=test%20api%20key&domain=test%20domain&rrid=test%20id&rrhost=test%20subdomain&rrvalue=10.0.0.1&rrttl=1000",
                    200,
                    &[],
                    br#"{ "reply": { "code": 300 } }"#,
                    move |_| {
                        update_called_clone.store(true, Ordering::Relaxed);
                    },
                );

                main().unwrap();

                assert_eq!(update_called.load(Ordering::Relaxed), update_expected);
            });
        }

        #[test]
        fn does_not_update_if_ip_unchanged() {
            run_test_scenario("10.0.0.1", false);
        }

        #[test]
        fn update_if_ip_changed() {
            run_test_scenario("10.0.0.2", true);
        }
    }
}
