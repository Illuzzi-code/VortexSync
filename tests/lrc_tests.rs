//! Pruebas de integración del parser LRC y del reloj de letras sincronizadas.

use vortexsync::lyrics::lrc::{parse_timestamp_ms, LrcDocument};

#[test]
fn parses_metadata_multi_timestamps_and_sorts() {
    let raw = "\u{feff}[ti:Canción Demo]\n\
[ar:Artista de Prueba]\n\
[al:Álbum de Prueba]\n\
[by:VortexSync Tester]\n\
[offset:+250]\n\
[00:20.00][00:05.50]Estribillo repetido\n\
[00:10.123]Verso con décimas\n\
[00:01]Intro sin decimales\n\
[00:20.00]  Estribillo con espacios  \n";

    let doc = LrcDocument::parse(raw);

    assert_eq!(doc.meta.title.as_deref(), Some("Canción Demo"));
    assert_eq!(doc.meta.artist.as_deref(), Some("Artista de Prueba"));
    assert_eq!(doc.meta.album.as_deref(), Some("Álbum de Prueba"));
    assert_eq!(doc.meta.by.as_deref(), Some("VortexSync Tester"));
    assert_eq!(doc.meta.offset_ms, 250);

    let times: Vec<i64> = doc.lines.iter().map(|l| l.time_ms).collect();
    assert_eq!(times, vec![1_000, 5_500, 10_123, 20_000, 20_000]);

    let texts: Vec<&str> = doc.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(
        texts,
        vec![
            "Intro sin decimales",
            "Estribillo repetido",
            "Verso con décimas",
            "Estribillo repetido",
            "Estribillo con espacios",
        ]
    );
    assert!(!doc.is_empty());
}

#[test]
fn strips_enhanced_word_timestamps() {
    let raw = "[00:12.00]<00:12.00>Hola <00:12.50>mundo <00:13.10>cruel\n\
[00:14.00]Te quiero <3 y <sin cerrar\n\
[00:15.00]Mezcla <00:15.20>con <00:15.60>palabras\n";

    let doc = LrcDocument::parse(raw);
    assert_eq!(doc.lines.len(), 3);
    assert_eq!(doc.lines[0].text, "Hola mundo cruel");
    assert_eq!(doc.lines[1].text, "Te quiero <3 y <sin cerrar");
    assert_eq!(doc.lines[2].text, "Mezcla con palabras");
    assert_eq!(doc.lines[0].time_ms, 12_000);
    assert_eq!(doc.lines[2].time_ms, 15_000);
}

#[test]
fn tolerates_garbage_empty_and_invalid_lines() {
    let raw = "[ar:Solo Metadatos]\n\
sin corchetes\n\
[00:05.00]   \n\
[00:61.00]Segundo inválido\n\
[00:99.00]Otro inválido\n\
[abc:def]Etiqueta desconocida\n\
[xx:yy]Texto raro\n\
[00:03.25]Línea válida\n\
[01:02.50]Línea final\n";

    let doc = LrcDocument::parse(raw);
    assert_eq!(doc.meta.artist.as_deref(), Some("Solo Metadatos"));
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(doc.lines[0].time_ms, 3_250);
    assert_eq!(doc.lines[0].text, "Línea válida");
    assert_eq!(doc.lines[1].time_ms, 62_500);
    assert_eq!(doc.lines[1].text, "Línea final");

    let empty = LrcDocument::parse("");
    assert!(empty.is_empty());
    assert_eq!(empty.active_line(10.0, 0), None);
}

#[test]
fn supports_hours_and_comma_decimals() {
    assert_eq!(parse_timestamp_ms("01:02:03.500"), Some(3_723_500));
    assert_eq!(parse_timestamp_ms("1:02,5"), Some(62_500));
    assert_eq!(parse_timestamp_ms("00:00.5"), Some(500));
    assert_eq!(parse_timestamp_ms("00:12.3456"), Some(12_345));
    assert_eq!(parse_timestamp_ms("00:12"), Some(12_000));
    assert_eq!(parse_timestamp_ms("00:12.abc"), None);

    let doc = LrcDocument::parse("[01:00:00.250]Una hora después\n[00:30.00]Primera\n");
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(doc.lines[0].time_ms, 30_000);
    assert_eq!(doc.lines[1].time_ms, 3_600_250);
    assert_eq!(doc.active_line(3_600.25, 0), Some(1));
}

#[test]
fn active_line_respects_boundaries_and_offset() {
    let doc = LrcDocument::parse(
        "[00:01.00]Primera\n[00:05.00]Segunda\n[00:10.00]Tercera\n",
    );
    assert_eq!(doc.lines.len(), 3);

    // Sin offset.
    assert_eq!(doc.active_line(-2.0, 0), None);
    assert_eq!(doc.active_line(0.0, 0), None);
    assert_eq!(doc.active_line(0.999, 0), None);
    assert_eq!(doc.active_line(1.0, 0), Some(0));
    assert_eq!(doc.active_line(4.999, 0), Some(0));
    assert_eq!(doc.active_line(5.0, 0), Some(1));
    assert_eq!(doc.active_line(9.99, 0), Some(1));
    assert_eq!(doc.active_line(10.0, 0), Some(2));
    assert_eq!(doc.active_line(500.0, 0), Some(2));
    assert_eq!(doc.active_line(f64::NAN, 0), None);
    assert_eq!(doc.active_line(f64::INFINITY, 0), None);

    // Offset positivo: la letra se retrasa.
    assert_eq!(doc.active_line(1.0, 500), None);
    assert_eq!(doc.active_line(1.499, 500), None);
    assert_eq!(doc.active_line(1.5, 500), Some(0));
    assert_eq!(doc.active_line(5.2, 500), Some(0));
    assert_eq!(doc.active_line(5.5, 500), Some(1));

    // Offset negativo: la letra se adelanta.
    assert_eq!(doc.active_line(0.0, -1000), Some(0));
    assert_eq!(doc.active_line(4.0, -1000), Some(1));
    assert_eq!(doc.active_line(9.0, -1000), Some(2));
}

#[test]
fn seek_time_round_trips_with_offset() {
    let doc = LrcDocument::parse("[00:01.00]A\n[00:05.00]B\n[00:00.20]Cero\n");
    assert_eq!(doc.lines.len(), 3);
    // Orden: 0.20 (0), 1.00 (1), 5.00 (2)
    assert_eq!(doc.lines[0].text, "Cero");

    assert_eq!(doc.seek_time_secs(0, 0), Some(0.2));
    assert_eq!(doc.seek_time_secs(1, 0), Some(1.0));
    assert_eq!(doc.seek_time_secs(2, 0), Some(5.0));
    assert_eq!(doc.seek_time_secs(2, 750), Some(5.75));
    // El offset negativo nunca produce tiempos negativos.
    assert_eq!(doc.seek_time_secs(0, -2_000), Some(0.0));
    assert_eq!(doc.seek_time_secs(99, 0), None);

    // Saltar a una línea y consultar el reloj en ese instante devuelve esa línea.
    for offset in [0i64, 320, -150] {
        for idx in 0..doc.lines.len() {
            let t = doc.seek_time_secs(idx, offset).expect("tiempo de salto");
            let active = doc.active_line(t, offset);
            if idx == 0 && offset < -200 {
                // Con offset muy negativo el salto se recorta a 0 y suena desde el inicio.
                assert_eq!(active, Some(0));
            } else {
                assert_eq!(active, Some(idx), "offset {offset}, idx {idx}, t {t}");
            }
        }
    }
}

#[test]
fn duplicate_timestamps_keep_stable_order_and_pick_last() {
    let doc = LrcDocument::parse(
        "[00:10.00]Primera en el mismo instante\n[00:10.00]Segunda en el mismo instante\n[00:02.00]Antes\n",
    );
    let texts: Vec<&str> = doc.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(
        texts,
        vec![
            "Antes",
            "Primera en el mismo instante",
            "Segunda en el mismo instante",
        ]
    );
    assert_eq!(doc.active_line(10.0, 0), Some(2));
    assert_eq!(doc.active_line(9.999, 0), Some(0));
}

#[test]
fn parses_zero_instants_at_start() {
    let doc = LrcDocument::parse("[00:00.00]Arranque\n[00:00.50]Siguiente\n");
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(doc.active_line(0.0, 0), Some(0));
    assert_eq!(doc.active_line(0.49, 0), Some(0));
    assert_eq!(doc.active_line(0.5, 0), Some(1));
    assert_eq!(doc.seek_time_secs(0, 0), Some(0.0));
}
