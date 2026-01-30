use codesearch::chunker::Chunker;
use codesearch::core::Chunk;

fn contains_chunk(chunks: &[Chunk], needle: &str) -> bool {
    chunks.iter().any(|chunk| chunk.content.contains(needle))
}

#[test]
fn chunker_javascript_top_level_nodes() {
    let content = include_str!("fixtures/sample-javascript.js");

    let chunker = Chunker::new(None, None, None);
    let chunks = chunker.chunk_file("proj", "src/app.js", content);

    assert!(!chunks.is_empty());
    assert!(contains_chunk(&chunks, "function demoFunctionAlpha"));
    assert!(contains_chunk(&chunks, "class DemoClassAlpha"));
    assert!(contains_chunk(&chunks, "const demoArrowAlpha"));
    assert!(chunks.iter().all(|chunk| chunk.language == "javascript"));
}

#[test]
fn chunker_typescript_top_level_nodes() {
    let content = include_str!("fixtures/sample-typescript.ts");

    let chunker = Chunker::new(None, None, None);
    let chunks = chunker.chunk_file("proj", "src/app.ts", content);

    assert!(!chunks.is_empty());
    assert!(contains_chunk(&chunks, "interface SampleWidgetProps"));
    assert!(contains_chunk(&chunks, "type SampleResult"));
    assert!(contains_chunk(&chunks, "enum SampleMode"));
    assert!(contains_chunk(&chunks, "abstract class SampleBase"));
    assert!(chunks.iter().all(|chunk| chunk.language == "typescript"));
}

#[test]
fn chunker_tsx_top_level_nodes() {
    let content = include_str!("fixtures/sample-tsx.tsx");

    let chunker = Chunker::new(None, None, None);
    let chunks = chunker.chunk_file("proj", "src/App.tsx", content);

    assert!(!chunks.is_empty());
    assert!(contains_chunk(&chunks, "interface CardProps"));
    assert!(contains_chunk(&chunks, "type CardVariant"));
    assert!(contains_chunk(&chunks, "function CardView"));
    assert!(chunks.iter().all(|chunk| chunk.language == "tsx"));
}

#[test]
fn chunker_hcl_blocks() {
    let content = r#"
resource "aws_s3_bucket" "main" {
  bucket = "demo"
}

module "vpc" {
  source = "./vpc"
}

variable "env" {
  type = string
}

output "bucket_id" {
  value = aws_s3_bucket.main.id
}
"#;

    let chunker = Chunker::new(None, None, None);
    let chunks = chunker.chunk_file("proj", "infra/main.tf", content);

    assert!(!chunks.is_empty());
    assert!(contains_chunk(&chunks, "resource \"aws_s3_bucket\" \"main\""));
    assert!(contains_chunk(&chunks, "module \"vpc\""));
    assert!(contains_chunk(&chunks, "variable \"env\""));
    assert!(contains_chunk(&chunks, "output \"bucket_id\""));
    assert!(chunks.iter().all(|chunk| chunk.language == "hcl"));
}

#[test]
fn chunker_java_top_level_nodes() {
    let content = include_str!("fixtures/sample-java.java");
    let chunker = Chunker::new(None, None, None);
    let chunks = chunker.chunk_file("proj", "src/Test.java", content);

    assert!(!chunks.is_empty());
    assert!(contains_chunk(&chunks, "interface SampleContract"));
    assert!(contains_chunk(&chunks, "class SampleService"));
    assert!(chunks.iter().all(|chunk| chunk.language == "java"));
}

#[test]
fn chunker_go_top_level_nodes() {
    let content = include_str!("fixtures/sample-go.go");
    let chunker = Chunker::new(None, None, None);
    let chunks = chunker.chunk_file("proj", "src/main.go", content);

    assert!(!chunks.is_empty());
    assert!(contains_chunk(&chunks, "type SampleItem struct"));
    assert!(contains_chunk(&chunks, "func SampleAdd"));
    assert!(chunks.iter().all(|chunk| chunk.language == "go"));
}

#[test]
fn chunker_python_top_level_nodes() {
    let content = include_str!("fixtures/sample-python.py");
    let chunker = Chunker::new(None, None, None);
    let chunks = chunker.chunk_file("proj", "src/main.py", content);

    assert!(!chunks.is_empty());
    assert!(contains_chunk(&chunks, "class ExampleModel"));
    assert!(contains_chunk(&chunks, "async def async_worker"));
    assert!(chunks.iter().all(|chunk| chunk.language == "python"));
}

#[test]
fn chunker_csharp_top_level_nodes() {
    let content = include_str!("fixtures/sample-csharp.cs");
    let chunker = Chunker::new(None, None, None);
    let chunks = chunker.chunk_file("proj", "src/Program.cs", content);

    assert!(!chunks.is_empty());
    assert!(contains_chunk(&chunks, "class ExampleService"));
    assert!(contains_chunk(&chunks, "interface IExampleContract"));
    assert!(chunks.iter().all(|chunk| chunk.language == "csharp"));
}

#[test]
fn chunker_c_cpp_top_level_nodes() {
    let content_c = include_str!("fixtures/sample-c.c");
    let content_cpp = include_str!("fixtures/sample-cpp.cpp");
    let chunker = Chunker::new(None, None, None);

    let chunks_c = chunker.chunk_file("proj", "src/sample.c", content_c);
    let chunks_cpp = chunker.chunk_file("proj", "src/sample.cpp", content_cpp);

    assert!(!chunks_c.is_empty());
    assert!(!chunks_cpp.is_empty());
    assert!(contains_chunk(&chunks_c, "typedef struct SamplePoint"));
    assert!(contains_chunk(&chunks_cpp, "class SampleBase"));
    assert!(chunks_c.iter().all(|chunk| chunk.language == "c"));
    assert!(chunks_cpp.iter().all(|chunk| chunk.language == "cpp"));
}


