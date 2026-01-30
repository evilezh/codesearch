use crate::core::Chunk;
use crate::utils::{hash_chunk, hash_file, normalize_path_separators};
use tiktoken_rs::{cl100k_base, get_bpe_from_model, CoreBPE};
use tree_sitter::{Language, Parser};

const DEFAULT_MAX_TOKENS: usize = 8000;
const DEFAULT_OVERLAP_TOKENS: usize = 200;

pub struct Chunker {
    max_tokens: usize,
    overlap_tokens: usize,
    tokenizer: Option<CoreBPE>,
}

impl Chunker {
    pub fn new(
        max_tokens: Option<usize>,
        overlap_tokens: Option<usize>,
        model: Option<String>,
    ) -> Self {
        let max_tokens = max_tokens.unwrap_or(DEFAULT_MAX_TOKENS).max(1);
        let overlap_tokens = overlap_tokens.unwrap_or(DEFAULT_OVERLAP_TOKENS);
        let overlap_tokens = overlap_tokens.min(max_tokens.saturating_sub(1));
        let tokenizer = model
            .as_deref()
            .and_then(|name| get_bpe_from_model(name).ok())
            .or_else(|| cl100k_base().ok());
        Self {
            max_tokens,
            overlap_tokens,
            tokenizer,
        }
    }

    pub fn max_tokens(&self) -> usize {
        self.max_tokens
    }

    pub fn set_max_tokens(&mut self, max_tokens: usize) {
        self.max_tokens = max_tokens.max(1);
        self.overlap_tokens = self.overlap_tokens.min(self.max_tokens.saturating_sub(1));
    }

    pub fn overlap_tokens(&self) -> usize {
        self.overlap_tokens
    }

    pub fn set_overlap_tokens(&mut self, overlap_tokens: usize) {
        self.overlap_tokens = overlap_tokens.min(self.max_tokens.saturating_sub(1));
    }

    pub fn chunk_file(&self, project: &str, path: &str, content: &str) -> Vec<Chunk> {
        let language = language_for_path(path);
        let file_hash = hash_file(content.as_bytes());
        let normalized_path = normalize_path_separators(path);

        let mut chunks = if let Some(language) = language {
            chunk_with_tree_sitter(project, &normalized_path, content, &file_hash, language)
        } else {
            Vec::new()
        };

        if chunks.is_empty() {
            chunks = chunk_whole_file(project, &normalized_path, content, &file_hash);
        }

        apply_token_limits(
            chunks,
            self.tokenizer.as_ref(),
            self.max_tokens,
            self.overlap_tokens,
        )
    }
}

fn chunk_with_tree_sitter(
    project: &str,
    path: &str,
    content: &str,
    file_hash: &str,
    language: Language,
) -> Vec<Chunk> {
    let mut parser = Parser::new();
    if parser.set_language(&language).is_err() {
        return Vec::new();
    }

    let tree = match parser.parse(content, None) {
        Some(tree) => tree,
        None => return Vec::new(),
    };

    let root = tree.root_node();
    let mut chunks = Vec::new();

    collect_named_children(
        project,
        path,
        content,
        file_hash,
        root,
        &mut chunks,
    );

    chunks
}

fn collect_named_children(
    project: &str,
    path: &str,
    content: &str,
    file_hash: &str,
    node: tree_sitter::Node,
    chunks: &mut Vec<Chunk>,
) {
    let mut child_cursor = node.walk();
    for child in node.children(&mut child_cursor) {
        if !child.is_named() {
            continue;
        }
        let start_line = child.start_position().row + 1;
        let end_line = child.end_position().row + 1;
        if end_line < start_line {
            continue;
        }

        let chunk_text = extract_lines(content, start_line, end_line);
        if chunk_text.trim().is_empty() {
            continue;
        }
        let chunk_hash = hash_chunk(file_hash, start_line, end_line, &chunk_text);
        chunks.push(Chunk {
            project: project.to_string(),
            path: path.to_string(),
            language: language_label_for_path(path),
            start_line,
            end_line,
            content: chunk_text,
            chunk_hash,
            file_hash: file_hash.to_string(),
        });
    }
}

fn chunk_whole_file(project: &str, path: &str, content: &str, file_hash: &str) -> Vec<Chunk> {
    if content.trim().is_empty() {
        return Vec::new();
    }
    let total_lines = content.lines().count().max(1);
    let chunk_hash = hash_chunk(file_hash, 1, total_lines, content);
    vec![Chunk {
        project: project.to_string(),
        path: path.to_string(),
        language: language_label_for_path(path),
        start_line: 1,
        end_line: total_lines,
        content: content.to_string(),
        chunk_hash,
        file_hash: file_hash.to_string(),
    }]
}

fn apply_token_limits(
    chunks: Vec<Chunk>,
    tokenizer: Option<&CoreBPE>,
    max_tokens: usize,
    overlap_tokens: usize,
) -> Vec<Chunk> {
    let Some(tokenizer) = tokenizer else {
        return chunks;
    };

    let mut out = Vec::new();
    for chunk in chunks {
        let mut pieces = split_chunk_by_tokens(&chunk, tokenizer, max_tokens, overlap_tokens);
        if pieces.is_empty() {
            pieces.push(chunk);
        }
        out.extend(pieces);
    }
    out
}

fn split_chunk_by_tokens(
    chunk: &Chunk,
    tokenizer: &CoreBPE,
    max_tokens: usize,
    overlap_tokens: usize,
) -> Vec<Chunk> {
    let token_ids = tokenizer.encode_ordinary(&chunk.content);
    if token_ids.len() <= max_tokens {
        return vec![chunk.clone()];
    }

    let tokens = match tokenizer.split_by_token_ordinary(&chunk.content) {
        Ok(tokens) => tokens,
        Err(_) => return vec![chunk.clone()],
    };

    let mut prefix_newlines = Vec::with_capacity(tokens.len() + 1);
    prefix_newlines.push(0usize);
    for token in &tokens {
        let count = token.matches('\n').count();
        let total = prefix_newlines.last().copied().unwrap_or(0) + count;
        prefix_newlines.push(total);
    }

    let overlap = overlap_tokens.min(max_tokens.saturating_sub(1));
    let stride = max_tokens.saturating_sub(overlap).max(1);
    let mut start_idx = 0usize;
    let mut out = Vec::new();

    while start_idx < tokens.len() {
        let end_idx = usize::min(start_idx + max_tokens, tokens.len());
        let text = tokens[start_idx..end_idx].concat();
        if text.trim().is_empty() {
            break;
        }
        let relative_start_line = prefix_newlines[start_idx] + 1;
        let relative_end_line = relative_start_line + (prefix_newlines[end_idx] - prefix_newlines[start_idx]);
        let start_line = chunk.start_line + relative_start_line - 1;
        let end_line = chunk.start_line + relative_end_line - 1;
        let chunk_hash = hash_chunk(&chunk.file_hash, start_line, end_line, &text);

        out.push(Chunk {
            project: chunk.project.clone(),
            path: chunk.path.clone(),
            language: chunk.language.clone(),
            start_line,
            end_line,
            content: text,
            chunk_hash,
            file_hash: chunk.file_hash.clone(),
        });

        if end_idx == tokens.len() {
            break;
        }
        start_idx = start_idx.saturating_add(stride);
    }

    out
}

fn extract_lines(content: &str, start_line: usize, end_line: usize) -> String {
    let lines: Vec<&str> = content.lines().collect();
    if start_line == 0 || start_line > lines.len() {
        return String::new();
    }
    let end = usize::min(end_line, lines.len());
    lines[start_line - 1..end].join("\n")
}

fn language_for_path(path: &str) -> Option<Language> {
    let ext = path.split('.').next_back()?.to_lowercase();
    match ext.as_str() {
        "js" | "jsx" => Some(tree_sitter_javascript::LANGUAGE.into()),
        "ts" => Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
        "tsx" => Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
        "java" => Some(tree_sitter_java::LANGUAGE.into()),
        "groovy" | "gradle" => Some(tree_sitter_groovy::LANGUAGE.into()),
        "cs" | "csx" => Some(tree_sitter_c_sharp::LANGUAGE.into()),
        "ps1" | "psm1" | "psd1" => Some(tree_sitter_powershell::LANGUAGE.into()),
        "go" => Some(tree_sitter_go::LANGUAGE.into()),
        "c" | "h" => Some(tree_sitter_c::LANGUAGE.into()),
        "cpp" | "hpp" | "cc" | "cxx" | "hxx" | "hh" => Some(tree_sitter_cpp::LANGUAGE.into()),
        "py" | "pyi" => Some(tree_sitter_python::LANGUAGE.into()),
        "rs" => Some(tree_sitter_rust::LANGUAGE.into()),
        "sh" | "bash" | "zsh" => Some(tree_sitter_bash::LANGUAGE.into()),
        "yaml" | "yml" => Some(tree_sitter_yaml::LANGUAGE.into()),
        "json" => Some(tree_sitter_json::LANGUAGE.into()),
        "html" | "htm" => Some(tree_sitter_html::LANGUAGE.into()),
        "css" => Some(tree_sitter_css::LANGUAGE.into()),
        "xml" => Some(tree_sitter_xml::LANGUAGE_XML.into()),
        "tf" | "tfvars" | "hcl" => Some(tree_sitter_hcl::LANGUAGE.into()),
        _ => None,
    }
}

fn language_label_for_path(path: &str) -> String {
    let ext = path.split('.').next_back().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "js" => "javascript",
        "jsx" => "jsx",
        "ts" => "typescript",
        "tsx" => "tsx",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "groovy" | "gradle" => "groovy",
        "cs" | "csx" => "csharp",
        "ps1" | "psm1" | "psd1" => "powershell",
        "go" => "go",
        "c" | "h" => "c",
        "cpp" | "hpp" | "cc" | "cxx" | "hxx" | "hh" => "cpp",
        "py" | "pyi" => "python",
        "rs" => "rust",
        "sh" | "bash" | "zsh" => "bash",
        "yaml" | "yml" => "yaml",
        "json" => "json",
        "md" => "markdown",
        "html" | "htm" => "html",
        "css" => "css",
        "log" => "log",
        "toml" => "toml",
        "xml" => "xml",
        "ini" | "cfg" | "conf" | "properties" => "config",
        "tf" | "tfvars" | "hcl" => "hcl",
        _ => "text",
    }
    .to_string()
}
