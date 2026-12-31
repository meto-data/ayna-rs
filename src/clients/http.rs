use reqwest::header::{HeaderValue, COOKIE, SET_COOKIE};
use reqwest::Url;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

/// A small persistent cookie store keyed by host. The original Python bridge
/// serialises `requests` cookies as a flat name/value map; we keep the same file
/// shape while still sending the right cookies to the right DEÜ subdomain.
#[derive(Default)]
pub struct PersistentJar {
    domains: Mutex<HashMap<String, BTreeMap<String, String>>>,
}

impl PersistentJar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn seed_flat(&self, cookies: &BTreeMap<String, String>) {
        let mut domains = self.domains.lock().unwrap();
        let entry = domains.entry("deu.edu.tr".to_string()).or_default();
        for (k, v) in cookies {
            entry.insert(k.clone(), v.clone());
        }
    }

    pub fn flat(&self) -> BTreeMap<String, String> {
        let domains = self.domains.lock().unwrap();
        let mut out = BTreeMap::new();
        for host in domains.keys() {
            if host != "deu.edu.tr" {
                if let Some(values) = domains.get(host) {
                    for (k, v) in values {
                        out.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        if let Some(values) = domains.get("deu.edu.tr") {
            for (k, v) in values {
                out.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        out
    }

    pub fn clear(&self) {
        self.domains.lock().unwrap().clear();
    }

    pub fn export_domains(&self) -> HashMap<String, BTreeMap<String, String>> {
        self.domains.lock().unwrap().clone()
    }

    pub fn seed_domains(&self, map: &HashMap<String, BTreeMap<String, String>>) {
        let mut domains = self.domains.lock().unwrap();
        for (host, entries) in map {
            let entry = domains.entry(host.clone()).or_default();
            for (k, v) in entries {
                entry.insert(k.clone(), v.clone());
            }
        }
    }

    fn cookie_header_for(&self, url: &Url) -> Option<HeaderValue> {
        let host = url.host_str()?;
        let mut labels: Vec<String> = Vec::new();
        let parts: Vec<&str> = host.split('.').collect();
        for i in 0..parts.len() {
            labels.push(parts[i..].join("."));
        }

        let domains = self.domains.lock().ok()?;
        let mut merged: BTreeMap<String, String> = BTreeMap::new();
        // Generic first, more specific later so specific values win.
        for label in labels.iter().rev() {
            if let Some(values) = domains.get(label) {
                for (k, v) in values {
                    merged.insert(k.clone(), v.clone());
                }
            }
        }
        if merged.is_empty() {
            return None;
        }
        let header = merged
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        HeaderValue::from_str(&header).ok()
    }

    fn store_set_cookie(&self, raw: &str, url: &Url) {
        let Some(host) = url.host_str() else {
            return;
        };
        let first = raw.split(';').next().unwrap_or("");
        let Some((name, value)) = first.split_once('=') else {
            return;
        };
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let value = value.trim();
        let mut domains = self.domains.lock().unwrap();
        let host_key = {
            let lower = raw.to_ascii_lowercase();
            if let Some(domain_attr) = lower
                .split(';')
                .find_map(|p| p.trim().strip_prefix("domain="))
            {
                domain_attr.trim_start_matches('.').to_string()
            } else {
                host.to_string()
            }
        };
        let entry = domains.entry(host_key).or_default();
        if value.is_empty()
            || raw.to_ascii_lowercase().contains("max-age=0")
            || raw
                .to_ascii_lowercase()
                .contains("expires=thu, 01 jan 1970")
        {
            entry.remove(name);
        } else {
            entry.insert(name.to_string(), value.to_string());
        }
    }
}

impl reqwest::cookie::CookieStore for PersistentJar {
    fn set_cookies(&self, cookie_headers: &mut dyn Iterator<Item = &HeaderValue>, url: &Url) {
        for header in cookie_headers {
            if let Ok(raw) = header.to_str() {
                // Multiple Set-Cookie values can be folded with a comma in some
                // servers; each header here is normally one cookie.
                self.store_set_cookie(raw, url);
            }
        }
        let _ = (COOKIE, SET_COOKIE);
    }

    fn cookies(&self, url: &Url) -> Option<HeaderValue> {
        self.cookie_header_for(url)
    }
}

pub fn default_headers() -> reqwest::header::HeaderMap {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::USER_AGENT,
        HeaderValue::from_static(
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36",
        ),
    );
    headers.insert(
        reqwest::header::ACCEPT,
        HeaderValue::from_static(
            "text/html,application/xhtml+xml,application/xml;q=0.9,application/json;q=0.9,*/*;q=0.8",
        ),
    );
    headers.insert(
        reqwest::header::ACCEPT_LANGUAGE,
        HeaderValue::from_static("tr-TR,tr;q=0.9,en-US;q=0.8,en;q=0.7"),
    );
    headers
}

pub fn text_with_spaces(el: scraper::ElementRef<'_>) -> String {
    el.text()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn stripped_strings(el: scraper::ElementRef<'_>) -> Vec<String> {
    el.text()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn tr_lower(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'İ' | 'I' | 'ı' => 'i',
            'Ş' => 'ş',
            'Ğ' => 'ğ',
            'Ü' => 'ü',
            'Ö' => 'ö',
            'Ç' => 'ç',
            other => other.to_lowercase().next().unwrap_or(other),
        })
        .collect()
}

/// GlobalSign GCC R46 OV TLS CA 2025 + GlobalSign Root R46.
/// `debis.deu.edu.tr` ve `obs.deu.edu.tr` sunucuları güncel yaprak sertifikayla
/// birlikte eski ara sertifika zinciri sunduğundan rustls doğrulaması için eklenir.
const DEU_GLOBALSIGN_CA_PEM: &str = "\
-----BEGIN CERTIFICATE-----\n\
MIIFfDCCA2SgAwIBAgIRAIRDWJCDb2c5QYLLnJpdyZ8wDQYJKoZIhvcNAQELBQAw\n\
RjELMAkGA1UEBhMCQkUxGTAXBgNVBAoTEEdsb2JhbFNpZ24gbnYtc2ExHDAaBgNV\n\
BAMTE0dsb2JhbFNpZ24gUm9vdCBSNDYwHhcNMjUwOTE3MDI1NTU2WhcNMjkwNjIz\n\
MDAwMDAwWjBUMQswCQYDVQQGEwJCRTEZMBcGA1UEChMQR2xvYmFsU2lnbiBudi1z\n\
YTEqMCgGA1UEAxMhR2xvYmFsU2lnbiBHQ0MgUjQ2IE9WIFRMUyBDQSAyMDI1MIIB\n\
IjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA1JyrGiv+210Lw4LTp9qxx9WC\n\
o6w8HnxcTKr5XwR6WwtKidGXriLqGXtBINGTi4HUZ1Vl3FUIvscLwNcq2DRLwjWs\n\
cYFNClVnuSw4CtwAcfa7Iltz+0FmFeh/KOWv5BfgCxAo9FaeXRG725b2eedo/7fb\n\
0zBc6M/XcfQREVteZ6GovnLE96+T8RzRImvX38Y8vZoulp/XWv3p09C1pgp/53+1\n\
itDl7xbrM4sglGNkeJ5LBN2dOR1sqWCMZ/V4a4cPQwopBtZis1vVh7/k4S6Ysgk0\n\
CTi5vei0RSEIhxoFk48BHSXzTA4FJxqjfauYCZ4M5tmZ/R5VgXOZ4Ck/PifnXQID\n\
AQABo4IBVTCCAVEwDgYDVR0PAQH/BAQDAgGGMBMGA1UdJQQMMAoGCCsGAQUFBwMB\n\
MBIGA1UdEwEB/wQIMAYBAf8CAQAwHQYDVR0OBBYEFGl0Pq/DWwGVSe4UQVqT+rEw\n\
mNqiMB8GA1UdIwQYMBaAFANcq3OBh6jMsKbVlOI2lkn/BZksMHsGCCsGAQUFBwEB\n\
BG8wbTAuBggrBgEFBQcwAYYiaHR0cDovL29jc3AuZ2xvYmFsU2lnbi5jb20vcm9v\n\
dHI0NjA7BggrBgEFBQcwAoYvaHR0cDovL3NlY3VyZS5nbG9iYWxzaWduLmNvbS9j\n\
YWNlcnQvcm9vdHI0Ni5jcnQwNgYDVR0fBC8wLTAroCmgJ4YlaHR0cDovL2NybC5n\n\
bG9iYWxzaWduLmNvbS9yb290cjQ2LmNybDAhBgNVHSAEGjAYMAgGBmeBDAECAjAM\n\
BgorBgEEAaAyCgECMA0GCSqGSIb3DQEBCwUAA4ICAQBEUTiKxe5jEintARUvLBm9\n\
qWZtGiOSV9E+3bntbFFBDBAroqwB6Cj53Zp/W08HwgxaPXdkVaRNYHB/eAatEtSm\n\
1ldtoorfPc+mVlzbwCwfbpIs2uqW5rF78ne37qy2o+iVnJptq9AzPnlC03+zhhB9\n\
JwmjUXVtPuqQZ96tFl0fAT77xGSLzCO8yfEDrxCqdWz2wneShSbCCsC15JB07OgO\n\
StE+MsVBkwe5+PNzAlAr8NZ6f8mzeY/FzaBzlhYw5+c1yyzXJqp+gjRXWrLpD3Ho\n\
hGOvIXIvCBnyVrYI/HPe6DR5w7oteui9Rt0xfUUudaTkt0iz7fc23eGboZ+bpvgT\n\
gbd/kYK6JOrxawMyfBYxrR5zDHIJX0Mws99DNgACKBUfFadKAfwFw0+0airY5WAI\n\
Xs8yhCb5XGwyzVpcB30BrQbWtqdI0PoE9usNvNbH3YFGfuS8oRmAJEgUUQnwOoGK\n\
jMWtHacw0n8QESdRM274LJvLd9nwawYU4svJpf06FtKPqGH3nXefL741NO9KzDAG\n\
PM11YScyJVfYdBDXFM86HU1fBGTKlkLcG/qMJxOqppY4wydRI3koSH6A78nO2QaJ\n\
yqjTOQyCNHaSlmGjdiOvhJ8y1PiazHnuvWBx6z+7JJF2ukqqfjlSARwyfkfnRUIY\n\
la7ZYEqcc56eoPAiElhvrg==\n\
-----END CERTIFICATE-----\n\
-----BEGIN CERTIFICATE-----\n\
MIIFRDCCBCygAwIBAgIQdai62Hj4rzBfct0cEUDfOjANBgkqhkiG9w0BAQwFADBM\n\
MSAwHgYDVQQLExdHbG9iYWxTaWduIFJvb3QgQ0EgLSBSMzETMBEGA1UEChMKR2xv\n\
YmFsU2lnbjETMBEGA1UEAxMKR2xvYmFsU2lnbjAeFw0xOTExMjAwMDAwMDBaFw0y\n\
OTAzMTgwMDAwMDBaMEYxCzAJBgNVBAYTAkJFMRkwFwYDVQQKExBHbG9iYWxTaWdu\n\
IG52LXNhMRwwGgYDVQQDExNHbG9iYWxTaWduIFJvb3QgUjQ2MIICIjANBgkqhkiG\n\
9w0BAQEFAAOCAg8AMIICCgKCAgEArKx0MuizZeW67UMmHaaJDUW6KYiypB1j3dPB\n\
LAlXiTmhVelnNHcMbuRVHVIl0hNrXuEdqbd9iTJfDZ6fLHpjYEAfprC2eI+ZVJYI\n\
WK7kBrxiBQIWv6+oIwO2lA+8bmzCy9Wmuwzp9sEC+yHeZt0Xq3RC7/B0LyX06mtV\n\
W5Dbnd9ehwpA+60Za/v3ymCI3trBj9au1X/UPIPu1xZMg0UzayfQhtAcLWvzq33x\n\
han1KNKt7/OESxyH/BOjOnKiWhEr1idxJ+2BLW1mgZKHtBtYesw/CvpGT014XPgr\n\
SOMEhMtd9rRqs2X8Qp5RJiMgyz0U+YHtZRYATxpkl2YIz4x74yvAnfkU8hvxVmoW\n\
vyyFhc14OJrrQmoCNBiDF06UVvi2grXzlt09875/IHc+exkjayzUcnNDV33g+Ndp\n\
Txc2BPnAkGA3Rd7mDNh0ja6com10XUK+BvXZZG4CEKyJsEw7B01AfiTFipiCeY6k\n\
p4IgjSP6J3HJ38ZBdKBN9pEW3EaMXyljMVlxDNhvwrYyffvmXVOmfhX8u3V8Xez4\n\
9hcc7MdrGcvze/ArB6XZbHlUdmydHKZuDul5DKgjaqPfGzAxn7FUe/5qy2aq3GXQ\n\
op5Kmgcha4GP28RZ+t4iwASc46pbNpPoPb16oZ0LdrELx539z5ioBsL4KqOhg6C3\n\
JXKlAuMCAwEAAaOCASYwggEiMA4GA1UdDwEB/wQEAwIBhjAPBgNVHRMBAf8EBTAD\n\
AQH/MB0GA1UdDgQWBBQDXKtzgYeozLCm1ZTiNpZJ/wWZLDAfBgNVHSMEGDAWgBSP\n\
8Et/qC5FJK5NUPpjmove4t0bvDA+BggrBgEFBQcBAQQyMDAwLgYIKwYBBQUHMAGG\n\
Imh0dHA6Ly9vY3NwMi5nbG9iYWxzaWduLmNvbS9yb290cjMwNgYDVR0fBC8wLTAr\n\
oCmgJ4YlaHR0cDovL2NybC5nbG9iYWxzaWduLmNvbS9yb290LXIzLmNybDBHBgNV\n\
HSAEQDA+MDwGBFUdIAAwNDAyBggrBgEFBQcCARYmaHR0cHM6Ly93d3cuZ2xvYmFs\n\
c2lnbi5jb20vcmVwb3NpdG9yeS8wDQYJKoZIhvcNAQEMBQADggEBAGBD9cJLVP2v\n\
gPSlomstHU38guKTe4ELEFOnM9OnuzK2HlzmgVSPdf4Go7r8FZt4+d8lVs7JPt2z\n\
THYK/cA1f/DYT56clWZO972GbvjOwmHop4LqAe902mRBxEo966EFsaBqwk8zzexW\n\
nPZ29CXHc3doU0wXhIPzch5d18Mp4y1RRjybOODc89QJSBataMU9rIHNTF6rePxw\n\
gL4/k/zrGiCRCRJ+iblTL/WIhm0ENfNJMTxlbMHxPYH4aiHarVBXpXPkiZ/85knD\n\
XNcnTUTZKEtY6xJExiC+5IHDjdnWz/V2d8MkQx+o7TPbwgF/SVcYcp0GPJG6RkLD\n\
rkNz7Wn9gck=\n\
-----END CERTIFICATE-----\n";

pub fn add_deu_tls_roots(mut builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    if let Ok(certs) = reqwest::Certificate::from_pem_bundle(DEU_GLOBALSIGN_CA_PEM.as_bytes()) {
        for cert in certs {
            builder = builder.add_root_certificate(cert);
        }
    }
    builder
}

/// Hassas dosya yazımı (şifre / oturum çerezi): dosya daha ilk açılışta
/// 0600 izinle geçici yola yazılıp atomik rename ile taşınır (TOCTOU yok).
pub fn write_secret_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", uuid::Uuid::new_v4().simple()));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let write_res = (|| -> std::io::Result<()> {
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// UTF-8 güvenli karakter kısaltma (bayt sınırı paniği olmaz).
pub fn truncate_utf8(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

pub fn decode_iso8859_9(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        let ch = match b {
            0x80 => '€',
            0x91 | 0x92 => '\'',
            0x93 | 0x94 => '"',
            0x96 | 0x97 => '-',
            0xD0 => 'Ğ',
            0xDD => 'İ',
            0xDE => 'Ş',
            0xF0 => 'ğ',
            0xFD => 'ı',
            0xFE => 'ş',
            other => other as char,
        };
        out.push(ch);
    }
    out
}
