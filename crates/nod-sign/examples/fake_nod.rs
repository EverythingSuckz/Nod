use nod_core::prompt::{PromptAnswer, PromptRequest};
use nod_core::testing::SoftKey;
use nod_protocol::{b64, unb64, unhex};

fn main() {
    assert_eq!(std::env::args().nth(1).as_deref(), Some("prompt"));
    let home = std::path::PathBuf::from(std::env::var_os("NOD_HOME").unwrap());
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    let request: PromptRequest = serde_json::from_str(&line).unwrap();
    let answer = match std::env::var("NOD_TEST_TAP").as_deref() {
        Ok("deny") => PromptAnswer::Deny { reason: std::env::var("NOD_TEST_REASON").ok() },
        Ok("crash") => return,
        Ok("wait") => {
            std::fs::write(home.join("opened"), "").unwrap();
            std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).unwrap();
            return std::fs::write(home.join("closed"), "").unwrap();
        }
        _ => {
            let key = SoftKey::from_bytes(&unhex(&std::env::var("NOD_TEST_KEY").unwrap()).unwrap());
            let signature = b64(&key.sign_as_passkey(&unb64(&request.object).unwrap()));
            PromptAnswer::Signed { signature }
        }
    };
    println!("{}", serde_json::to_string(&answer).unwrap());
}
