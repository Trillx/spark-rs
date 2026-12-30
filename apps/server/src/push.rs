//! Notifications to phones and browsers with their app closed: Web Push
//! (RFC 8030). The browser maker's push service carries each message, which
//! is encrypted for the one device (RFC 8291), so the service sees when a
//! notification goes but not what it says. The server signs each with its
//! own key (VAPID, RFC 8292).

use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use aws_lc_rs::aead::{self, AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, ECDH_P256, PrivateKey, UnparsedPublicKey};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Prk, Salt};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::files::Secrets;

const KEY_NAME: &str = "push-key";
/// Who runs this, for a push service with a complaint: the app, as whoever
/// runs the server isn't the push service's to know.
const CONTACT: &str = "https://github.com/Trillx/spark-rs";
/// How long a push service keeps a notification for a phone that's off.
const KEEP_SECONDS: i64 = 24 * 60 * 60;
/// How long a signature is good for; RFC 8292 allows a day.
const SIGNED_SECONDS: i64 = 12 * 60 * 60;
const RECORD_SIZE: u32 = 4096;
/// Waits before trying again when a push service is busy or can't be reached.
const RETRIES: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(30)];

/// Where and how to reach one device: a browser's `PushSubscription`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    pub endpoint: String,
    pub keys: Keys,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    pub p256dh: String,
    pub auth: String,
}

/// What the service worker shows (`web/sw.js`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub title: String,
    pub body: String,
    /// A new notification takes the place of one with the same tag.
    pub tag: String,
    /// The number for the app's icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<usize>,
    /// When it's no longer worth showing (Unix ms), if that's before
    /// `KEEP_SECONDS`.
    #[serde(skip)]
    pub until: Option<i64>,
}

impl Note {
    /// How long a push service keeps it, in seconds; with 0 it reaches only
    /// a phone that's on.
    fn keep(&self, now_ms: i64) -> i64 {
        let left = self.until.map(|until| (until - now_ms) / 1000);
        left.unwrap_or(KEEP_SECONDS).clamp(0, KEEP_SECONDS)
    }
}

/// How a delivery ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Delivered {
    Yes,
    /// The device turned notifications off or deleted the app.
    Gone,
}

impl Subscription {
    /// Whether the server may send there: only to browser makers' push
    /// services, so a paired device can't point it at other computers.
    pub fn check(&self) -> Result<()> {
        let url = Url::parse(&self.endpoint).context("That isn't a push address.")?;
        let host = url.host_str().unwrap_or_default();
        let known = ["fcm.googleapis.com", "updates.push.services.mozilla.com"].contains(&host)
            || [".push.apple.com", ".notify.windows.com"]
                .iter()
                .any(|end| host.ends_with(end));
        if url.scheme() != "https" || url.port().is_some() || !known {
            bail!("spark-rs doesn't know this browser's push service.");
        }
        self.decoded().map(|_| ())
    }

    fn decoded(&self) -> Result<(Vec<u8>, Vec<u8>)> {
        // Some browsers pad them.
        let decode = |s: &str| URL_SAFE_NO_PAD.decode(s.trim_end_matches('='));
        let key = decode(&self.keys.p256dh)?;
        let auth = decode(&self.keys.auth)?;
        if key.len() != 65 || auth.len() != 16 {
            bail!("The browser's push keys are damaged.");
        }
        Ok((key, auth))
    }
}

pub struct Pusher {
    http: reqwest::Client,
    key: EcdsaKeyPair,
}

impl Pusher {
    /// With the server's key, made on its first start. Phones subscribe to
    /// that key: with another, they'd all have to turn notifications on again.
    pub fn open(secrets: &Secrets) -> Result<Self> {
        let algorithm = &ECDSA_P256_SHA256_FIXED_SIGNING;
        let saved = match secrets.get(KEY_NAME)? {
            Some(saved) => URL_SAFE_NO_PAD.decode(saved)?,
            None => {
                let new = EcdsaKeyPair::generate_pkcs8(algorithm, &SystemRandom::new())
                    .map_err(|_| anyhow!("Couldn't make a push key"))?;
                secrets.set(KEY_NAME, &URL_SAFE_NO_PAD.encode(new.as_ref()))?;
                new.as_ref().to_vec()
            }
        };
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            key: EcdsaKeyPair::from_pkcs8(algorithm, &saved)
                .map_err(|_| anyhow!("The push key is damaged"))?,
        })
    }

    /// What browsers subscribe with (`applicationServerKey`).
    pub fn public_key(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.key.public_key().as_ref())
    }

    /// Sends `note` to one device, trying again a few times.
    pub async fn send(&self, to: &Subscription, note: &Note, now_ms: i64) -> Result<Delivered> {
        let mut retries = RETRIES.iter();
        loop {
            let failed = match self.try_send(to, note, now_ms).await {
                Ok(status) if status.is_success() => return Ok(Delivered::Yes),
                Ok(StatusCode::NOT_FOUND | StatusCode::GONE) => return Ok(Delivered::Gone),
                Ok(status) if status.is_server_error() || status == 429 => {
                    anyhow!("the push service answered {status}")
                }
                Ok(status) => bail!("the push service answered {status}"),
                // Without the address, which is the device's alone.
                Err(e) => match e.downcast::<reqwest::Error>() {
                    Ok(e) => anyhow!("couldn't reach the push service: {}", e.without_url()),
                    Err(e) => return Err(e),
                },
            };
            match retries.next() {
                Some(&wait) => tokio::time::sleep(wait).await,
                None => return Err(failed),
            }
        }
    }

    async fn try_send(&self, to: &Subscription, note: &Note, now_ms: i64) -> Result<StatusCode> {
        let origin = Url::parse(&to.endpoint)?.origin().ascii_serialization();
        let body = encrypt(to, &serde_json::to_vec(note)?)?;
        let answer = self
            .http
            .post(&to.endpoint)
            .header("Authorization", self.signature(&origin, now_ms / 1000)?)
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header("TTL", note.keep(now_ms))
            .header("Urgency", "high")
            .body(body)
            .send()
            .await?;
        Ok(answer.status())
    }

    fn signature(&self, origin: &str, now: i64) -> Result<String> {
        let encode = |json: serde_json::Value| URL_SAFE_NO_PAD.encode(json.to_string());
        let header = encode(serde_json::json!({"typ": "JWT", "alg": "ES256"}));
        let claims = encode(serde_json::json!({
            "aud": origin, "exp": now + SIGNED_SECONDS, "sub": CONTACT,
        }));
        let signed = format!("{header}.{claims}");
        let signature = self
            .key
            .sign(&SystemRandom::new(), signed.as_bytes())
            .map_err(|_| anyhow!("Couldn't sign a notification"))?;
        Ok(format!(
            "vapid t={signed}.{}, k={}",
            URL_SAFE_NO_PAD.encode(signature),
            self.public_key()
        ))
    }
}

fn encrypt(to: &Subscription, text: &[u8]) -> Result<Vec<u8>> {
    let mut salt = [0; 16];
    aws_lc_rs::rand::fill(&mut salt).map_err(|_| anyhow!("no random numbers"))?;
    let sender = PrivateKey::generate(&ECDH_P256).map_err(|_| anyhow!("Couldn't make a key"))?;
    encrypt_with(to, text, salt, &sender)
}

/// RFC 8291: the device's keys and a key made for this message give the one
/// it's encrypted with.
fn encrypt_with(
    to: &Subscription,
    text: &[u8],
    salt: [u8; 16],
    sender: &PrivateKey,
) -> Result<Vec<u8>> {
    let failed = || anyhow!("Couldn't encrypt a notification");
    let (device, auth) = to.decoded()?;
    let public = sender.compute_public_key().map_err(|_| failed())?;
    let public = public.as_ref();
    let shared = agreement::agree(
        sender,
        UnparsedPublicKey::new(&ECDH_P256, &device),
        failed(),
        |shared| Ok(Salt::new(HKDF_SHA256, &auth).extract(shared)),
    )?;
    let ikm: [u8; 32] = expand(&shared, &[b"WebPush: info\0", &device, public])?;
    let prk = Salt::new(HKDF_SHA256, &salt).extract(&ikm);
    let key: [u8; 16] = expand(&prk, &[b"Content-Encoding: aes128gcm\0"])?;
    let nonce: [u8; aead::NONCE_LEN] = expand(&prk, &[b"Content-Encoding: nonce\0"])?;

    // One record, the last: its text ends with 2.
    let mut sealed = [text, &[2]].concat();
    LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).map_err(|_| failed())?)
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::empty(),
            &mut sealed,
        )
        .map_err(|_| failed())?;
    Ok([
        &salt[..],
        &RECORD_SIZE.to_be_bytes(),
        &[public.len() as u8],
        public,
        &sealed,
    ]
    .concat())
}

fn expand<const N: usize>(prk: &Prk, info: &[&[u8]]) -> Result<[u8; N]> {
    struct Length(usize);
    impl KeyType for Length {
        fn len(&self) -> usize {
            self.0
        }
    }
    let mut out = [0; N];
    prk.expand(info, Length(N))
        .and_then(|okm| okm.fill(&mut out))
        .map_err(|_| anyhow!("Couldn't derive a key"))?;
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey as Verifier};

    use super::*;
    use crate::files::TestDir;

    pub fn subscription(endpoint: &str) -> Subscription {
        Subscription {
            endpoint: endpoint.into(),
            keys: Keys {
                p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
                auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
            },
        }
    }

    #[test]
    fn encrypts_as_the_rfcs_example() {
        let decode = |s: &str| URL_SAFE_NO_PAD.decode(s).unwrap();
        let sender = PrivateKey::from_private_key(
            &ECDH_P256,
            &decode("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw"),
        )
        .unwrap();
        let salt = decode("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let sealed = encrypt_with(
            &subscription("https://push.example.net/"),
            b"When I grow up, I want to be a watermelon",
            salt,
            &sender,
        )
        .unwrap();
        assert_eq!(
            URL_SAFE_NO_PAD.encode(sealed),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml\
             mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT\
             pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn signs_for_one_push_service_with_a_key_that_lasts() {
        let dir = TestDir::new("vapid");
        let secrets = Secrets::open(&dir.0, &dir.0).unwrap();
        let pusher = Pusher::open(&secrets).unwrap();
        assert_eq!(
            Pusher::open(&secrets).unwrap().public_key(),
            pusher.public_key()
        );

        let header = pusher
            .signature("https://web.push.apple.com", 1_000)
            .unwrap();
        let (token, key) = header
            .strip_prefix("vapid t=")
            .and_then(|h| h.split_once(", k="))
            .unwrap();
        assert_eq!(key, pusher.public_key());
        let (signed, signature) = token.rsplit_once('.').unwrap();
        Verifier::new(
            &ECDSA_P256_SHA256_FIXED,
            URL_SAFE_NO_PAD.decode(key).unwrap(),
        )
        .verify(
            signed.as_bytes(),
            &URL_SAFE_NO_PAD.decode(signature).unwrap(),
        )
        .unwrap();
        let claims = URL_SAFE_NO_PAD
            .decode(signed.split_once('.').unwrap().1)
            .unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&claims).unwrap();
        assert_eq!(claims["aud"], "https://web.push.apple.com");
        assert_eq!(claims["exp"], 1_000 + 12 * 60 * 60);
    }

    #[test]
    fn a_push_service_keeps_an_alert_until_its_event_starts() {
        let note = |until| Note {
            title: "Review".into(),
            body: String::new(),
            tag: String::new(),
            badge: None,
            until,
        };
        assert_eq!(note(None).keep(5_000), KEEP_SECONDS);
        assert_eq!(note(Some(605_000)).keep(5_000), 600);
        assert_eq!(note(Some(1_000)).keep(5_000), 0, "past it");
        assert_eq!(note(Some(i64::MAX)).keep(5_000), KEEP_SECONDS);
        let told = serde_json::to_string(&note(Some(1))).unwrap();
        assert!(!told.contains("until"), "the phone needn't know");
    }

    #[test]
    fn sends_only_to_push_services() {
        for good in [
            "https://web.push.apple.com/QGuQyavXutnMH",
            "https://fcm.googleapis.com/fcm/send/abc:def",
            "https://updates.push.services.mozilla.com/wpush/v2/gAAA",
            "https://wns2-bl2p.notify.windows.com/w/?token=BQ",
        ] {
            subscription(good).check().unwrap();
        }
        for bad in [
            "http://web.push.apple.com/x",
            "https://web.push.apple.com:8443/x",
            "https://127.0.0.1/x",
            "https://push.apple.com.evil.example/x",
            "https://evilpush.apple.com.example/x",
            "https://pve01/x",
            "nonsense",
        ] {
            assert!(subscription(bad).check().is_err(), "{bad}");
        }
        let mut short = subscription("https://web.push.apple.com/x");
        short.keys.auth = "AAAA".into();
        assert!(short.check().is_err());
    }
}
