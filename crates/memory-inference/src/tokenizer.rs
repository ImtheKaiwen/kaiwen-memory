//! A WordPiece tokenizer for BERT-family vocabularies (`vocab.txt`, one token per line).
//!
//! Scope: lower-casing, whitespace/punctuation/CJK splitting and greedy longest-match WordPiece,
//! with `[CLS]`/`[SEP]` and truncation. It does not strip accents (no Unicode normalisation
//! tables are bundled), and it does not read SentencePiece or byte-level BPE vocabularies; a
//! package that needs those is refused as unsupported until a tokenizer is added (ADR-0043).
//! The vocabulary file is pinned by SHA-256 in the manifest, which is the tokenizer identity.

use crate::InferenceError;
use std::collections::HashMap;

const MAX_VOCAB: usize = 1_000_000;
const MAX_WORD_CHARS: usize = 100;

pub struct WordPiece {
    vocab: HashMap<String, u32>,
    cls: u32,
    sep: u32,
    pad: u32,
    unk: u32,
}

pub struct Encoded {
    pub ids: Vec<u32>,
    pub mask: Vec<u32>,
    /// True when the text was cut at the token limit.
    pub truncated: bool,
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0x2A700..=0x2B73F
        | 0x2B740..=0x2B81F | 0x2B820..=0x2CEAF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F)
}

impl WordPiece {
    pub fn from_vocab(text: &str) -> Result<Self, InferenceError> {
        let mut vocab = HashMap::new();
        for (i, line) in text.lines().enumerate() {
            if i >= MAX_VOCAB {
                return Err(InferenceError::Unsupported("vocabulary too large".into()));
            }
            let tok = line.trim_end_matches('\r');
            if tok.is_empty() {
                return Err(InferenceError::Manifest(
                    "vocabulary has an empty line".into(),
                ));
            }
            vocab.entry(tok.to_string()).or_insert(i as u32);
        }
        let get = |t: &str| {
            vocab.get(t).copied().ok_or_else(|| {
                InferenceError::Unsupported(format!("vocabulary lacks the special token {t}"))
            })
        };
        Ok(Self {
            cls: get("[CLS]")?,
            sep: get("[SEP]")?,
            pad: get("[PAD]")?,
            unk: get("[UNK]")?,
            vocab,
        })
    }

    pub fn vocab_size(&self) -> usize {
        self.vocab.len()
    }

    pub fn pad_id(&self) -> u32 {
        self.pad
    }

    fn basic_split(text: &str) -> Vec<String> {
        let mut words = Vec::new();
        let mut cur = String::new();
        let flush = |cur: &mut String, words: &mut Vec<String>| {
            if !cur.is_empty() {
                words.push(std::mem::take(cur));
            }
        };
        for c in text.chars() {
            if c.is_whitespace() {
                flush(&mut cur, &mut words);
            } else if c.is_control() {
                // dropped, as in BERT's cleaning step
            } else if c.is_ascii_punctuation() || is_cjk(c) {
                flush(&mut cur, &mut words);
                words.push(c.to_lowercase().collect());
            } else {
                cur.extend(c.to_lowercase());
            }
        }
        flush(&mut cur, &mut words);
        words
    }

    fn word_pieces(&self, word: &str, out: &mut Vec<u32>) {
        let chars: Vec<char> = word.chars().collect();
        if chars.len() > MAX_WORD_CHARS {
            out.push(self.unk);
            return;
        }
        let mut pieces = Vec::new();
        let mut start = 0;
        while start < chars.len() {
            let mut end = chars.len();
            let mut found = None;
            while start < end {
                let mut s: String = chars[start..end].iter().collect();
                if start > 0 {
                    s.insert_str(0, "##");
                }
                if let Some(id) = self.vocab.get(&s) {
                    found = Some(*id);
                    break;
                }
                end -= 1;
            }
            match found {
                Some(id) => {
                    pieces.push(id);
                    start = end;
                }
                None => {
                    // the whole word becomes one unknown token, as in BERT
                    out.push(self.unk);
                    return;
                }
            }
        }
        out.extend(pieces);
    }

    /// `[CLS] tokens [SEP]`, cut so that the total is at most `max_tokens`.
    pub fn encode(&self, text: &str, max_tokens: usize) -> Encoded {
        let mut body = Vec::new();
        for w in Self::basic_split(text) {
            self.word_pieces(&w, &mut body);
        }
        let room = max_tokens.saturating_sub(2);
        let truncated = body.len() > room;
        body.truncate(room);
        let mut ids = Vec::with_capacity(body.len() + 2);
        ids.push(self.cls);
        ids.extend(body);
        ids.push(self.sep);
        let mask = vec![1; ids.len()];
        Encoded {
            ids,
            mask,
            truncated,
        }
    }
}

/// The tokenizer of a package: chosen by the file the manifest pins in the tokenizer role.
/// `*.txt` is a WordPiece vocabulary (built in); `*.json` is a Hugging Face `tokenizer.json`
/// (needs the `candle` feature, which brings the `tokenizers` crate: Unigram, BPE, WordPiece).
pub enum Tokenizer {
    WordPiece(WordPiece),
    #[cfg(feature = "candle")]
    Json(Box<tokenizers::Tokenizer>),
}

impl Tokenizer {
    /// `name` is the pinned file name (its extension picks the format), `bytes` its verified
    /// content.
    pub fn load(name: &str, bytes: &[u8]) -> Result<Self, InferenceError> {
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        match ext.as_str() {
            "txt" => {
                let text = std::str::from_utf8(bytes).map_err(|_| {
                    InferenceError::Runtime("tokenizer file is not readable text".into())
                })?;
                Ok(Self::WordPiece(WordPiece::from_vocab(text)?))
            }
            #[cfg(feature = "candle")]
            "json" => {
                let t = tokenizers::Tokenizer::from_bytes(bytes)
                    .map_err(|e| InferenceError::Runtime(format!("tokenizer.json: {e}")))?;
                Ok(Self::Json(Box::new(t)))
            }
            #[cfg(not(feature = "candle"))]
            "json" => Err(InferenceError::Unsupported(
                "tokenizer.json needs the candle feature of this build".into(),
            )),
            _ => Err(InferenceError::Unsupported(
                "the tokenizer file must be a .txt vocabulary or a tokenizer.json".into(),
            )),
        }
    }

    /// Identity of the tokenizer *implementation*, part of the embedding space: the same file run
    /// by different code may split text differently. Bump when the code's behaviour changes; the
    /// golden token tests pin it.
    pub fn implementation(&self) -> &'static str {
        match self {
            Self::WordPiece(_) => "wordpiece-builtin-1",
            #[cfg(feature = "candle")]
            Self::Json(_) => "hf-tokenizers-0.23.2",
        }
    }

    /// The padding token by its conventional name, `None` when the vocabulary has neither: the
    /// model configuration must then declare it. Never guessed.
    pub fn pad_id(&self) -> Option<u32> {
        match self {
            Self::WordPiece(w) => Some(w.pad_id()),
            #[cfg(feature = "candle")]
            Self::Json(t) => ["[PAD]", "<pad>"].iter().find_map(|p| t.token_to_id(p)),
        }
    }

    /// Whether `id` names a token of this vocabulary.
    pub fn has_id(&self, id: u32) -> bool {
        match self {
            Self::WordPiece(w) => (id as usize) < w.vocab_size(),
            #[cfg(feature = "candle")]
            Self::Json(t) => t.id_to_token(id).is_some(),
        }
    }

    pub fn encode(&self, text: &str, max_tokens: usize) -> Result<Encoded, InferenceError> {
        match self {
            Self::WordPiece(w) => Ok(w.encode(text, max_tokens)),
            #[cfg(feature = "candle")]
            Self::Json(t) => {
                let e = t
                    .encode(text, true)
                    .map_err(|e| InferenceError::Runtime(format!("tokenizer: {e}")))?;
                let mut ids = e.get_ids().to_vec();
                let truncated = ids.len() > max_tokens;
                if truncated && max_tokens >= 2 {
                    // keep the closing special token, as the Hugging Face truncation does
                    let last = *ids.last().expect("longer than max_tokens");
                    ids.truncate(max_tokens - 1);
                    ids.push(last);
                }
                if ids.is_empty() {
                    return Err(InferenceError::Runtime("empty encoding".into()));
                }
                let mask = vec![1; ids.len()];
                Ok(Encoded {
                    ids,
                    mask,
                    truncated,
                })
            }
        }
    }
}
