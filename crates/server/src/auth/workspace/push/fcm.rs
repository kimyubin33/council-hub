use super::{Delivery, Gateway};
use gcp_auth::{CustomServiceAccount, TokenProvider};
use serde_json::{Value, json};
use uuid::Uuid;

pub struct Fcm {
    credentials: CustomServiceAccount,
    client: reqwest::Client,
    endpoint: String,
}
fn message(token: &str, binding: Uuid) -> Value {
    json!({"message":{"token":token,"data":{"binding":binding},
        "android":{"priority":"HIGH","ttl":"300s","collapse_key":"council","restricted_package_name":"org.council.workroom"}}})
}
fn unregistered(body: &Value) -> bool {
    body["error"]["details"].as_array().is_some_and(|items| {
        items.iter().any(|v| {
            v["@type"] == "type.googleapis.com/google.firebase.fcm.v1.FcmError"
                && v["errorCode"] == "UNREGISTERED"
        })
    })
}
impl Fcm {
    pub fn from_env() -> Result<Option<Self>, &'static str> {
        let Some(path) = std::env::var_os("COUNCIL_FCM_CREDENTIALS") else {
            return Ok(None);
        };
        let invalid = "FCM 서비스 계정 설정을 확인하세요.";
        let raw = std::fs::read_to_string(path).map_err(|_| invalid)?;
        let fields: Value = serde_json::from_str(&raw).map_err(|_| invalid)?;
        if fields["type"] != "service_account"
            || fields["token_uri"] != "https://oauth2.googleapis.com/token"
        {
            return Err(invalid);
        }
        let credentials = CustomServiceAccount::from_json(&raw).map_err(|_| invalid)?;
        let project = credentials
            .project_id()
            .filter(|id| {
                !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
            .ok_or(invalid)?;
        let endpoint = format!("https://fcm.googleapis.com/v1/projects/{project}/messages:send");
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| invalid)?;
        Ok(Some(Self {
            credentials,
            endpoint,
            client,
        }))
    }
}
#[async_trait::async_trait]
impl Gateway for Fcm {
    async fn send(&self, token: &str, binding: Uuid) -> Delivery {
        let Ok(bearer) = self
            .credentials
            .token(&["https://www.googleapis.com/auth/firebase.messaging"])
            .await
        else {
            return Delivery::Retry;
        };
        let Ok(response) = self
            .client
            .post(&self.endpoint)
            .bearer_auth(bearer.as_str())
            .json(&message(token, binding))
            .send()
            .await
        else {
            return Delivery::Retry;
        };
        if response.status().is_success() {
            return Delivery::Sent;
        }
        if response.status() == reqwest::StatusCode::NOT_FOUND
            && response
                .json::<Value>()
                .await
                .is_ok_and(|v| unregistered(&v))
        {
            return Delivery::Unregistered;
        }
        Delivery::Retry
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_data_never_reaches_the_android_tray() {
        let id = Uuid::now_v7();
        let m = message("device", id);
        assert_eq!(m["message"]["data"], json!({"binding":id}));
        assert!(m["message"].get("notification").is_none());
        assert_eq!(
            m["message"]["android"]["restricted_package_name"],
            "org.council.workroom"
        );
    }
    #[test]
    fn generic_provider_errors_do_not_invalidate_devices() {
        assert!(!unregistered(&json!({"error":{"status":"NOT_FOUND"}})));
        assert!(unregistered(
            &json!({"error":{"details":[{"@type":"type.googleapis.com/google.firebase.fcm.v1.FcmError","errorCode":"UNREGISTERED"}]}})
        ));
    }
}
