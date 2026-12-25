//! Pruebas de integración del cliente LRCLIB contra un servidor HTTP local simulado
//! (tokio + TcpListener, sin dependencias extra) y de la selección de candidatos.

use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use vortexsync::lyrics::lrclib::{pick_best, LrclibClient, LrclibError, LrclibRecord};

/// Servidor HTTP/1.1 mínimo que responde `(matcher, status, body)`.
/// El matcher puede ser una ruta exacta (`/api/get?...`) o un prefijo terminado en `*`.
struct MockServer {
    base_url: String,
    requests: Arc<Mutex<Vec<String>>>,
    handle: JoinHandle<()>,
}

impl MockServer {
    async fn start(routes: Vec<(&str, u16, &str)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
        let addr = listener.local_addr().expect("addr mock");
        let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let reqs = requests.clone();
        let routes: Arc<Vec<(String, u16, String)>> = Arc::new(
            routes
                .into_iter()
                .map(|(m, s, b)| (m.to_string(), s, b.to_string()))
                .collect(),
        );

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let reqs = reqs.clone();
                let routes = routes.clone();
                tokio::spawn(async move {
                    let mut data: Vec<u8> = Vec::new();
                    let mut buf = [0u8; 4096];
                    loop {
                        match sock.read(&mut buf).await {
                            Ok(0) => break,
                            Ok(n) => {
                                data.extend_from_slice(&buf[..n]);
                                if data.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                                if data.len() > 64 * 1024 {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let text = String::from_utf8_lossy(&data);
                    let target = text
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("")
                        .to_string();
                    {
                        let mut guard = reqs.lock().unwrap_or_else(|e| e.into_inner());
                        guard.push(target.clone());
                    }
                    let matched = routes
                        .iter()
                        .find(|(m, _, _)| *m == target)
                        .or_else(|| {
                            routes.iter().find(|(m, _, _)| {
                                m.strip_suffix('*')
                                    .map(|prefix| target.starts_with(prefix))
                                    .unwrap_or(false)
                            })
                        });
                    let (status, body) = match matched {
                        Some((_, s, b)) => (*s, b.as_str()),
                        None => (404, r#"{"code":404,"name":"NotFound","message":"no route"}"#),
                    };
                    let reason = match status {
                        200 => "OK",
                        404 => "Not Found",
                        429 => "Too Many Requests",
                        500 => "Internal Server Error",
                        _ => "Status",
                    };
                    let response = format!(
                        "HTTP/1.1 {status} {reason}\r\n\
Content-Type: application/json; charset=utf-8\r\n\
Content-Length: {}\r\n\
Connection: close\r\n\
\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(response.as_bytes()).await;
                    let _ = sock.flush().await;
                });
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            requests,
            handle,
        }
    }

    fn take_requests(&self) -> Vec<String> {
        let mut guard = self
            .requests
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

fn decode_component(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                match (hi, lo) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 3;
                    }
                    _ => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn query_pairs(target: &str) -> Vec<(String, String)> {
    let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (decode_component(k), decode_component(v))
        })
        .collect()
}

fn find_pair<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn rec_json(id: i64, title: &str, artist: &str, dur: f64, synced: bool, plain: bool) -> String {
    let synced_field = if synced {
        format!(r#""[00:01.00]{title}""#)
    } else {
        "null".to_string()
    };
    let plain_field = if plain {
        format!(r#""{title}""#)
    } else {
        "null".to_string()
    };
    format!(
        r#"{{"id":{id},"trackName":"{title}","artistName":"{artist}","albumName":"Album {id}","duration":{dur},"instrumental":false,"plainLyrics":{plain_field},"syncedLyrics":{synced_field}}}"#
    )
}

const RICK_SYNCED_BODY: &str = r#"{
  "id": 42,
  "trackName": "Never Gonna Give You Up",
  "artistName": "Rick Astley",
  "albumName": "Whenever You Need Somebody",
  "duration": 213.5,
  "instrumental": false,
  "plainLyrics": "We're no strangers to love\nYou know the rules and so do I",
  "syncedLyrics": "[00:18.50] We're no strangers to love\n[00:22.80] You know the rules and so do I"
}"#;

#[tokio::test]
async fn get_exact_sends_expected_query_and_parses_record() {
    let server = MockServer::start(vec![("/api/get*", 200, RICK_SYNCED_BODY)]).await;
    let client = LrclibClient::with_base_url(&server.base_url).expect("cliente");

    let record = client
        .get_exact(
            "  Rick Astley  ",
            "Never Gonna Give You Up",
            Some("Whenever You Need Somebody"),
            Some(213.4),
        )
        .await
        .expect("sin error de red")
        .expect("registro encontrado");

    assert_eq!(record.id, Some(42));
    assert_eq!(record.title(), "Never Gonna Give You Up");
    assert_eq!(record.artist(), "Rick Astley");
    assert_eq!(record.album_name.as_deref(), Some("Whenever You Need Somebody"));
    assert_eq!(record.duration, Some(213.5));
    assert_eq!(record.duration_ms(), 213_500);
    assert!(record.has_synced());
    assert!(record.has_plain());
    assert!(record.has_lyrics());
    assert!(!record.is_instrumental());
    assert!(record
        .synced_lyrics
        .as_deref()
        .unwrap_or("")
        .starts_with("[00:18.50]"));

    let reqs = server.take_requests();
    assert_eq!(reqs.len(), 1);
    assert!(reqs[0].starts_with("/api/get?"), "target inesperado: {}", reqs[0]);
    let pairs = query_pairs(&reqs[0]);
    assert_eq!(find_pair(&pairs, "artist_name"), Some("Rick Astley"));
    assert_eq!(find_pair(&pairs, "track_name"), Some("Never Gonna Give You Up"));
    assert_eq!(find_pair(&pairs, "album_name"), Some("Whenever You Need Somebody"));
    // El cliente redondea la duración a segundos enteros.
    assert_eq!(find_pair(&pairs, "duration"), Some("213"));
    assert_eq!(pairs.len(), 4);
}

#[tokio::test]
async fn get_exact_404_returns_none_and_omits_empty_optional_params() {
    let server = MockServer::start(vec![(
        "/api/get*",
        404,
        r#"{"code":404,"name":"TrackNotFound","message":"not found"}"#,
    )])
    .await;
    let client = LrclibClient::with_base_url(&server.base_url).expect("cliente");

    let res = client
        .get_exact("Artist", "Title", Some("   "), Some(0.0))
        .await
        .expect("404 no es error");
    assert!(res.is_none());

    // Sin artista o sin título no se llama a la red.
    assert!(client
        .get_exact("", "Title", None, None)
        .await
        .expect("sin red")
        .is_none());
    assert!(client
        .get_exact("Artist", "   ", None, None)
        .await
        .expect("sin red")
        .is_none());

    let reqs = server.take_requests();
    assert_eq!(reqs.len(), 1, "solo la primera llamada debe tocar la red");
    let pairs = query_pairs(&reqs[0]);
    assert_eq!(pairs.len(), 2);
    assert_eq!(find_pair(&pairs, "artist_name"), Some("Artist"));
    assert_eq!(find_pair(&pairs, "track_name"), Some("Title"));
    assert_eq!(find_pair(&pairs, "album_name"), None);
    assert_eq!(find_pair(&pairs, "duration"), None);
}

#[tokio::test]
async fn lookup_falls_back_to_structured_search_on_404_and_prefers_synced() {
    let body = format!(
        "[{},{}]",
        rec_json(1, "Song", "Artist", 200.0, false, true),
        rec_json(2, "Song", "Artist", 201.0, true, true),
    );
    let server = MockServer::start(vec![
        ("/api/get*", 404, r#"{"code":404}"#),
        ("/api/search*", 200, &body),
    ])
    .await;
    let client = LrclibClient::with_base_url(&server.base_url).expect("cliente");

    let found = client
        .lookup("Artist", "Song", None, Some(200.5))
        .await
        .expect("sin error")
        .expect("mejor candidato");

    assert_eq!(found.id, Some(2), "debe preferir la versión sincronizada");
    assert!(found.has_synced());
    assert!(found.synced_lyrics.as_deref().unwrap_or("").contains("Song"));

    let reqs = server.take_requests();
    assert_eq!(reqs.len(), 2, "get + búsqueda estructurada: {reqs:?}");
    assert!(reqs[0].starts_with("/api/get?"));
    assert!(reqs[1].starts_with("/api/search?"), "target: {}", reqs[1]);
    let pairs = query_pairs(&reqs[1]);
    assert_eq!(find_pair(&pairs, "track_name"), Some("Song"));
    assert_eq!(find_pair(&pairs, "artist_name"), Some("Artist"));
}

#[tokio::test]
async fn lookup_uses_complete_exact_record_without_searching() {
    let server = MockServer::start(vec![("/api/get*", 200, RICK_SYNCED_BODY)]).await;
    let client = LrclibClient::with_base_url(&server.base_url).expect("cliente");

    let found = client
        .lookup("Rick Astley", "Never Gonna Give You Up", None, Some(213.0))
        .await
        .expect("sin error")
        .expect("registro exacto");

    assert_eq!(found.id, Some(42));
    assert!(found.has_synced());
    let reqs = server.take_requests();
    assert_eq!(reqs.len(), 1);
    assert!(reqs[0].starts_with("/api/get?"));
}

#[tokio::test]
async fn lookup_ignores_empty_exact_record_and_searches() {
    let empty_exact = r#"{"id":1,"trackName":"Song","artistName":"Artist","instrumental":false}"#;
    let body = format!("[{}]", rec_json(9, "Song", "Artist", 200.0, true, true));
    let server = MockServer::start(vec![
        ("/api/get*", 200, empty_exact),
        ("/api/search*", 200, &body),
    ])
    .await;
    let client = LrclibClient::with_base_url(&server.base_url).expect("cliente");

    let found = client
        .lookup("Artist", "Song", None, Some(200.0))
        .await
        .expect("sin error")
        .expect("candidato de búsqueda");
    assert_eq!(found.id, Some(9));
    assert!(found.has_synced());

    let reqs = server.take_requests();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0].starts_with("/api/get?"));
    assert!(reqs[1].starts_with("/api/search?"));
}

#[tokio::test]
async fn lookup_falls_back_to_free_search_when_structured_is_empty() {
    let free_body = format!("[{}]", rec_json(7, "Song", "Artist", 200.0, true, true));
    let server = MockServer::start(vec![
        ("/api/get*", 404, r#"{"code":404}"#),
        ("/api/search?track_name=*", 200, "[]"),
        ("/api/search?q=*", 200, &free_body),
    ])
    .await;
    let client = LrclibClient::with_base_url(&server.base_url).expect("cliente");

    let found = client
        .lookup("Artist", "Song", None, None)
        .await
        .expect("sin error")
        .expect("candidato de búsqueda libre");
    assert_eq!(found.id, Some(7));

    let reqs = server.take_requests();
    assert_eq!(reqs.len(), 3, "get + estructurada + libre: {reqs:?}");
    assert!(reqs[0].starts_with("/api/get?"));
    assert!(reqs[1].starts_with("/api/search?track_name="));
    assert!(reqs[2].starts_with("/api/search?q="), "target: {}", reqs[2]);
    let pairs = query_pairs(&reqs[2]);
    assert_eq!(find_pair(&pairs, "q"), Some("Artist Song"));
}

#[tokio::test]
async fn lookup_with_only_title_skips_get_and_uses_free_search() {
    let body = format!("[{}]", rec_json(3, "Only Title", "Some Artist", 120.0, true, true));
    let server = MockServer::start(vec![("/api/search?q=*", 200, &body)]).await;
    let client = LrclibClient::with_base_url(&server.base_url).expect("cliente");

    let found = client
        .lookup("", "Only Title", None, None)
        .await
        .expect("sin error")
        .expect("resultado por título");
    assert_eq!(found.id, Some(3));

    let reqs = server.take_requests();
    assert_eq!(reqs.len(), 1);
    assert!(reqs[0].starts_with("/api/search?q="));
    let pairs = query_pairs(&reqs[0]);
    assert_eq!(find_pair(&pairs, "q"), Some("Only Title"));
}

#[tokio::test]
async fn lookup_returns_none_when_nothing_matches() {
    let server = MockServer::start(vec![
        ("/api/get*", 404, r#"{"code":404}"#),
        (
            "/api/search*",
            200,
            r#"[{"id":5,"trackName":"Otra canción","artistName":"Otro","instrumental":false}]"#,
        ),
    ])
    .await;
    let client = LrclibClient::with_base_url(&server.base_url).expect("cliente");

    let found = client
        .lookup("Artist", "Song", None, None)
        .await
        .expect("sin error");
    assert!(found.is_none());
    let reqs = server.take_requests();
    assert_eq!(reqs.len(), 3, "get + estructurada + libre: {reqs:?}");
}

#[tokio::test]
async fn search_parses_records_and_short_circuits_empty_queries() {
    let body = r#"[
      {"id":1,"trackName":"Uno","artistName":"A","syncedLyrics":"[00:01.00]Uno","plainLyrics":"Uno","duration":10},
      {"id":2,"trackName":"Dos"}
    ]"#;
    let server = MockServer::start(vec![("/api/search*", 200, body)]).await;
    let client = LrclibClient::with_base_url(&server.base_url).expect("cliente");

    let records = client.search("  uno dos  ").await.expect("búsqueda");
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].title(), "Uno");
    assert!(records[0].has_synced());
    assert_eq!(records[0].duration_ms(), 10_000);
    assert_eq!(records[1].title(), "Dos");
    assert_eq!(records[1].artist(), "Artista desconocido");
    assert!(!records[1].has_lyrics());
    assert_eq!(records[1].duration_ms(), 0);

    let empty = client.search("   ").await.expect("consulta vacía");
    assert!(empty.is_empty());

    let reqs = server.take_requests();
    assert_eq!(reqs.len(), 1, "la consulta vacía no debe tocar la red");
    let pairs = query_pairs(&reqs[0]);
    assert_eq!(find_pair(&pairs, "q"), Some("uno dos"));
}

#[tokio::test]
async fn http_errors_are_reported_with_status_and_body() {
    let server = MockServer::start(vec![(
        "/api/search*",
        500,
        r#"{"code":500,"name":"ServerError","message":"fallo interno"}"#,
    )])
    .await;
    let client = LrclibClient::with_base_url(&server.base_url).expect("cliente");

    let err = client.search("algo").await.expect_err("debe fallar");
    match &err {
        LrclibError::Http { status, body } => {
            assert_eq!(*status, 500);
            assert!(body.contains("ServerError"));
        }
        other => panic!("variante inesperada: {other:?}"),
    }
    let text = err.to_string();
    assert!(text.contains("HTTP 500"), "mensaje: {text}");
}

#[tokio::test]
async fn invalid_json_is_reported_as_json_error() {
    let server = MockServer::start(vec![("/api/search*", 200, "esto no es json")]).await;
    let client = LrclibClient::with_base_url(&server.base_url).expect("cliente");

    let err = client.search("algo").await.expect_err("debe fallar");
    assert!(matches!(err, LrclibError::Json(_)), "error: {err:?}");

    // Un 200 con JSON válido pero de forma incompatible también es error JSON.
    let server2 = MockServer::start(vec![("/api/get*", 200, "12345")]).await;
    let client2 = LrclibClient::with_base_url(&server2.base_url).expect("cliente");
    let err2 = client2
        .get_exact("A", "B", None, None)
        .await
        .expect_err("número en lugar de objeto");
    assert!(matches!(err2, LrclibError::Json(_)), "error: {err2:?}");
}

#[tokio::test]
async fn network_failure_on_unreachable_server_is_network_error() {
    // Puerto reservado y cerrado inmediatamente: la conexión debe ser rechazada.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    drop(listener);

    let client =
        LrclibClient::with_base_url(&format!("http://{addr}")).expect("cliente");
    let err = client.search("algo").await.expect_err("debe fallar");
    assert!(matches!(err, LrclibError::Network(_)), "error: {err:?}");
}

#[test]
fn pick_best_prefers_synced_over_plain_when_both_match() {
    let plain = LrclibRecord {
        id: Some(1),
        track_name: Some("Never Gonna Give You Up".into()),
        artist_name: Some("Rick Astley".into()),
        duration: Some(213.0),
        plain_lyrics: Some("letra".into()),
        ..Default::default()
    };
    let synced = LrclibRecord {
        id: Some(2),
        synced_lyrics: Some("[00:01.00]letra".into()),
        ..plain.clone()
    };
    let best = pick_best(&[plain.clone(), synced.clone()], "Never Gonna Give You Up", "Rick Astley", Some(213.0))
        .expect("mejor");
    assert_eq!(best.id, Some(2));
    let best2 = pick_best(&[synced, plain], "Never Gonna Give You Up", "Rick Astley", Some(213.0))
        .expect("mejor");
    assert_eq!(best2.id, Some(2));
}

#[test]
fn pick_best_penalizes_wrong_duration_and_ignores_empty_records() {
    let synced_far = LrclibRecord {
        id: Some(1),
        track_name: Some("Song".into()),
        artist_name: Some("Artist".into()),
        duration: Some(260.0), // 60 s de diferencia
        synced_lyrics: Some("[00:01.00]Song".into()),
        ..Default::default()
    };
    let plain_exact = LrclibRecord {
        id: Some(2),
        track_name: Some("Song".into()),
        artist_name: Some("Artist".into()),
        duration: Some(200.0),
        plain_lyrics: Some("Song".into()),
        ..Default::default()
    };
    let empty = LrclibRecord {
        id: Some(3),
        track_name: Some("Song".into()),
        artist_name: Some("Artist".into()),
        duration: Some(200.0),
        ..Default::default()
    };
    let best = pick_best(
        &[empty.clone(), synced_far.clone(), plain_exact.clone()],
        "Song",
        "Artist",
        Some(200.0),
    )
    .expect("mejor");
    assert_eq!(best.id, Some(2), "la duración exacta debe pesar más que el bonus synced");

    // Sin duración conocida, gana la sincronizada.
    let best_no_dur = pick_best(&[plain_exact, synced_far], "Song", "Artist", None).expect("mejor");
    assert_eq!(best_no_dur.id, Some(1));

    // Un registro instrumental es válido; uno vacío nunca.
    assert!(pick_best(&[empty], "Song", "Artist", Some(200.0)).is_none());
    assert!(pick_best(&[], "Song", "Artist", Some(200.0)).is_none());
}

/// Prueba real contra https://lrclib.net (desactivada por defecto).
/// Ejecutar con: `cargo test --test lrclib_tests -- --ignored`
#[tokio::test]
#[ignore = "requiere acceso a Internet a lrclib.net"]
async fn live_lrclib_lookup_smoke() {
    let client = LrclibClient::new().expect("cliente real");
    let found = client
        .lookup("Rick Astley", "Never Gonna Give You Up", None, Some(213.0))
        .await
        .expect("consulta real")
        .expect("debería existir en LRCLIB");
    assert!(
        found.has_lyrics() || found.is_instrumental(),
        "registro sin contenido utilizable: {found:?}"
    );
    assert!(
        found.title().to_lowercase().contains("never gonna"),
        "título inesperado: {}",
        found.title()
    );

    let results = client.search("never gonna give you up").await.expect("búsqueda real");
    assert!(!results.is_empty(), "la búsqueda real debería devolver resultados");
}
