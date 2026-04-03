/// Configuration for text chunking.
#[derive(Debug, Clone)]
pub struct ChunkConfig {
    pub max_tokens: usize,
    pub overlap_tokens: usize,
    pub min_chunk_size: usize,
}

impl Default for ChunkConfig {
    fn default() -> Self {
        Self {
            max_tokens: 512,
            overlap_tokens: 50,
            min_chunk_size: 64,
        }
    }
}

/// A chunk of text with metadata about its position.
#[derive(Debug, Clone)]
pub struct Chunk {
    pub text: String,
    pub byte_start: usize,
    pub byte_end: usize,
    pub index: usize,
}

/// Split text into chunks respecting paragraph/sentence/word boundaries.
///
/// Strategy: split into segments (paragraphs, then sentences within large paragraphs),
/// then pack segments into chunks of at most `max_tokens` whitespace-split tokens,
/// with `overlap_tokens` overlap between adjacent chunks.
pub fn chunk_text(text: &str, config: &ChunkConfig) -> Vec<Chunk> {
    let text = text.trim();
    if text.is_empty() {
        return vec![];
    }

    // Count total tokens
    let total_tokens: usize = text.split_whitespace().count();

    // If the entire text fits in a single chunk, return it as-is
    if total_tokens <= config.max_tokens {
        return vec![Chunk {
            text: text.to_string(),
            byte_start: 0,
            byte_end: text.len(),
            index: 0,
        }];
    }

    // Break text into small segments respecting paragraph then sentence boundaries
    let segments = text_to_segments(text);

    // Now pack segments into chunks
    let mut chunks = Vec::new();
    let mut current_words: Vec<String> = Vec::new();
    let mut chunk_index = 0;

    for segment in &segments {
        let seg_words: Vec<String> = segment
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        if seg_words.is_empty() {
            continue;
        }

        // If adding this segment would exceed max_tokens, flush current chunk
        if !current_words.is_empty()
            && current_words.len() + seg_words.len() > config.max_tokens
        {
            emit_chunk(text, &current_words, &mut chunks, &mut chunk_index);
            // Overlap: keep last overlap_tokens words
            let overlap_start = current_words.len().saturating_sub(config.overlap_tokens);
            current_words = current_words[overlap_start..].to_vec();
        }

        // If a single segment is larger than max_tokens, split it by word windows
        if seg_words.len() > config.max_tokens {
            let mut i = 0;
            while i < seg_words.len() {
                let space = config.max_tokens - current_words.len();
                let end = (i + space).min(seg_words.len());
                current_words.extend_from_slice(&seg_words[i..end]);
                i = end;

                if current_words.len() >= config.max_tokens {
                    emit_chunk(text, &current_words, &mut chunks, &mut chunk_index);
                    let overlap_start =
                        current_words.len().saturating_sub(config.overlap_tokens);
                    current_words = current_words[overlap_start..].to_vec();
                }
            }
        } else {
            current_words.extend(seg_words);
        }
    }

    // Flush remaining words
    if !current_words.is_empty() {
        if current_words.len() >= config.min_chunk_size || chunks.is_empty() {
            emit_chunk(text, &current_words, &mut chunks, &mut chunk_index);
        } else if let Some(last) = chunks.last_mut() {
            // Append short remainder to the last chunk
            let remainder = current_words.join(" ");
            last.text.push(' ');
            last.text.push_str(&remainder);
            last.byte_end = last.byte_start + last.text.len();
        }
    }

    chunks
}

fn emit_chunk(
    _original: &str,
    words: &[String],
    chunks: &mut Vec<Chunk>,
    chunk_index: &mut usize,
) {
    let chunk_text = words.join(" ");
    // byte offsets are approximate since we reconstructed from words
    let byte_start = 0; // simplified: exact offsets would need tracking
    chunks.push(Chunk {
        byte_end: byte_start + chunk_text.len(),
        byte_start,
        text: chunk_text,
        index: *chunk_index,
    });
    *chunk_index += 1;
}

/// Break text into segments: first by paragraphs, then further split large paragraphs
/// by sentences.
fn text_to_segments(text: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let paragraphs = split_paragraphs(text);
    for para in paragraphs {
        let word_count = para.split_whitespace().count();
        if word_count > 512 {
            // Large paragraph — split into sentences
            segments.extend(split_sentences(&para));
        } else {
            segments.push(para);
        }
    }
    segments
}

/// Split text on paragraph boundaries (double newlines).
fn split_paragraphs(text: &str) -> Vec<String> {
    text.split("\n\n")
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

/// Split a paragraph into sentences. Heuristic: split on `. ` followed by uppercase,
/// or on `.\n`, `? `, `! `.
fn split_sentences(text: &str) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut current = String::new();

    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        current.push(chars[i]);

        let is_sentence_end = matches!(chars[i], '.' | '?' | '!')
            && (i + 1 >= chars.len()
                || (i + 1 < chars.len()
                    && (chars[i + 1] == ' ' || chars[i + 1] == '\n')
                    && (i + 2 >= chars.len() || chars[i + 2].is_uppercase())));

        if is_sentence_end {
            let trimmed = current.trim().to_string();
            if !trimmed.is_empty() {
                sentences.push(trimmed);
            }
            current.clear();
            // Skip the space after the sentence end
            if i + 1 < chars.len() && (chars[i + 1] == ' ' || chars[i + 1] == '\n') {
                i += 1;
            }
        }

        i += 1;
    }

    let trimmed = current.trim().to_string();
    if !trimmed.is_empty() {
        sentences.push(trimmed);
    }

    sentences
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_text_produces_no_chunks() {
        let config = ChunkConfig::default();
        let chunks = chunk_text("", &config);
        assert!(chunks.is_empty());
    }

    #[test]
    fn whitespace_only_produces_no_chunks() {
        let config = ChunkConfig::default();
        let chunks = chunk_text("   \n\n  ", &config);
        assert!(chunks.is_empty());
    }

    #[test]
    fn short_text_produces_single_chunk() {
        let config = ChunkConfig::default();
        let text = "This is a short piece of text that should fit in one chunk.";
        let chunks = chunk_text(text, &config);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].text, text);
        assert_eq!(chunks[0].index, 0);
    }

    #[test]
    fn long_text_produces_multiple_chunks() {
        let config = ChunkConfig {
            max_tokens: 100,
            overlap_tokens: 10,
            min_chunk_size: 10,
        };

        // Generate a 1000-word document
        let words: Vec<String> = (0..1000).map(|i| format!("word{}", i)).collect();
        let text = words.join(" ");

        let chunks = chunk_text(&text, &config);
        assert!(chunks.len() > 1);

        // Each chunk should be <= max_tokens words
        for chunk in &chunks {
            let word_count = chunk.text.split_whitespace().count();
            assert!(word_count <= config.max_tokens, "chunk too large: {word_count}");
        }
    }

    #[test]
    fn chunks_have_overlap() {
        let config = ChunkConfig {
            max_tokens: 50,
            overlap_tokens: 10,
            min_chunk_size: 10,
        };

        let words: Vec<String> = (0..200).map(|i| format!("word{}", i)).collect();
        let text = words.join(" ");

        let chunks = chunk_text(&text, &config);
        assert!(chunks.len() >= 2);

        // Check that adjacent chunks share some words (overlap)
        for i in 0..chunks.len() - 1 {
            let words_a: Vec<&str> = chunks[i].text.split_whitespace().collect();
            let words_b: Vec<&str> = chunks[i + 1].text.split_whitespace().collect();

            // The end of chunk A should overlap with the start of chunk B
            let tail_a: Vec<&str> = words_a[words_a.len().saturating_sub(config.overlap_tokens)..]
                .to_vec();
            let head_b: Vec<&str> = words_b[..tail_a.len().min(words_b.len())].to_vec();

            assert_eq!(
                tail_a, head_b,
                "chunks {} and {} should overlap",
                i,
                i + 1
            );
        }
    }

    #[test]
    fn paragraph_boundaries_preserved() {
        let config = ChunkConfig {
            max_tokens: 20,
            overlap_tokens: 3,
            min_chunk_size: 5,
        };

        let para1 = (0..15)
            .map(|i| format!("alpha{}", i))
            .collect::<Vec<_>>()
            .join(" ");
        let para2 = (0..15)
            .map(|i| format!("beta{}", i))
            .collect::<Vec<_>>()
            .join(" ");
        let text = format!("{}\n\n{}", para1, para2);

        let chunks = chunk_text(&text, &config);
        assert!(chunks.len() >= 2);

        // First chunk should primarily contain alpha words
        assert!(chunks[0].text.contains("alpha0"));
    }

    #[test]
    fn chunk_indices_are_sequential() {
        let config = ChunkConfig {
            max_tokens: 50,
            overlap_tokens: 10,
            min_chunk_size: 10,
        };

        let words: Vec<String> = (0..300).map(|i| format!("w{}", i)).collect();
        let text = words.join(" ");

        let chunks = chunk_text(&text, &config);
        for (i, chunk) in chunks.iter().enumerate() {
            assert_eq!(chunk.index, i);
        }
    }
}
