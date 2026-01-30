use codesearch::chunker::Chunker;
use codesearch::metadata::MetadataStore;
use codesearch::core::ChunkMeta;

#[test]
fn chunker_fallback_tracks_lines() {
    let chunker = Chunker::new(Some(8), Some(0), None);
    let content = "line1\nline2\nline3\nline4\nline5\nline6\nline7";
    let chunks = chunker.chunk_file("demo", "demo.txt", content);
    assert!(!chunks.is_empty());
    assert_eq!(chunks[0].start_line, 1);
    assert_eq!(chunks.last().unwrap().end_line, 7);
}

#[test]
fn metadata_store_roundtrip() {
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("metadata");
    let store = MetadataStore::open(&db_path).unwrap();

    store.set_file_hash("proj", "file.txt", "hash123").unwrap();
    assert_eq!(store.get_file_hash("proj", "file.txt"), Some("hash123".to_string()));

    let meta = ChunkMeta {
        start_line: 1,
        end_line: 2,
        language: "text".to_string(),
        chunk_hash: "chunk123".to_string(),
    };
    store.set_chunk_meta("proj", "file.txt", &meta).unwrap();

    assert_eq!(store.count_paths("proj").unwrap(), 1);
    assert_eq!(store.count_chunks("proj").unwrap(), 1);

    store.delete_path("proj", "file.txt").unwrap();
    assert_eq!(store.get_file_hash("proj", "file.txt"), None);
}


