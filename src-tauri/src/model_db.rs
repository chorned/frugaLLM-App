// Notice: Portions of this file are derivative works based on the LiteLLM project, originally licensed under the MIT License.
use lazy_static::lazy_static;
use serde::{Deserialize, Serialize};

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

lazy_static! {
    pub static ref MODEL_REGISTRY: ModelIntelligenceRegistry = ModelIntelligenceRegistry::new();
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ModelScore {
    pub score: f32,
}

#[derive(Clone)]
pub struct ModelIntelligenceRegistry {
    scores: Arc<RwLock<HashMap<String, ModelScore>>>,
}

impl Default for ModelIntelligenceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ModelIntelligenceRegistry {
    #[allow(dead_code)]
    pub fn new() -> Self {
        let json_str = include_str!(concat!(env!("OUT_DIR"), "/model_db.json"));
        let mut db: HashMap<String, ModelScore> =
            serde_json::from_str(json_str).unwrap_or_default();

        // Seed default foundational intelligence benchmarks to guarantee baseline scores
        let seed_models = [
            // Modern Google Frontier & Flash Models
            ("google/gemini-3.1-pro-preview", 88.0),
            ("google/gemini-pro", 88.0),
            ("google/gemini-3.8-flash", 78.0),
            ("google/gemini-3.7-flash", 77.0),
            ("google/gemini-3.6-flash", 76.0),
            ("google/gemini-3.5-flash", 75.0),
            ("google/gemini-flash", 76.0),
            ("google/gemini-3.5-flash-lite", 67.0),
            ("google/gemini-flash-lite", 66.0),
            ("google/gemini-3.1-flash-lite", 65.0),
            ("google/gemini-3.1-flash-lite-preview", 64.0),
            ("google/gemini-3-flash-preview", 73.0),
            ("google/gemini-omni-flash-preview", 73.0),
            ("google/gemini-2.0-pro", 82.0),
            ("google/gemini-2.0-flash", 70.0),
            ("google/gemini-2.0-flash-lite", 63.0),
            ("google/gemini-1.5-pro", 76.0),
            ("google/gemini-1.5-flash", 65.0),
            ("google/gemini-1.5-flash-8b", 55.0),
            
            // Google Gemma Family (Open Weights)
            ("google/gemma-4-31b-it", 63.2),
            ("google/gemma-4-26b-a4b-it", 56.2),
            ("google/gemma-4-12b-it", 48.5),
            ("google/gemma-4-e4b-it", 42.0),
            ("google/gemma-4-e2b-it", 36.5),
            ("google/gemma-2-27b-it", 61.0),
            ("google/gemma-2-9b-it", 52.0),
            ("google/gemma-2-2b-it", 38.0),

            // Anthropic Claude Family
            ("anthropic/claude-3.7-sonnet", 92.0),
            ("anthropic/claude-3.5-sonnet", 85.0),
            ("anthropic/claude-3.5-haiku", 58.0),
            ("anthropic/claude-3-opus", 78.0),
            ("anthropic/claude-3-sonnet", 68.0),
            ("anthropic/claude-3-haiku", 48.0),

            // OpenAI Frontier & Reasoning Models
            ("openai/o3-mini", 86.0),
            ("openai/o1", 90.0),
            ("openai/o1-mini", 78.0),
            ("openai/gpt-4o", 82.0),
            ("openai/gpt-4o-mini", 60.0),
            ("openai/gpt-4-turbo", 76.0),

            // DeepSeek Family
            ("deepseek/deepseek-r1", 89.0),
            ("deepseek/deepseek-chat", 80.0),
            ("deepseek/deepseek-v3", 80.0),

            // Meta Llama Family
            ("meta-llama/llama-3.3-70b-instruct", 72.0),
            ("meta-llama/llama-3.1-405b-instruct", 84.0),
            ("meta-llama/llama-3.1-70b-instruct", 70.0),
            ("meta-llama/llama-3.1-8b-instruct", 52.0),
            ("meta-llama/llama-3.2-3b-instruct", 42.0),
            ("meta-llama/llama-3.2-1b-instruct", 32.0),

            // Qwen Family
            ("qwen/qwen-2.5-72b-instruct", 76.0),
            ("qwen/qwen-2.5-coder-32b-instruct", 74.0),
            ("qwen/qwen-2.5-14b-instruct", 62.0),
            ("qwen/qwen-2.5-7b-instruct", 50.0),

            // Mistral Family
            ("mistralai/mistral-large-2411", 78.0),
            ("mistralai/codestral-2501", 72.0),
            ("mistralai/mistral-small", 58.0),
            ("mistralai/mistral-7b-instruct", 45.0),

            // Specialized & Partner Roster
            ("z-ai/glm-5.2", 52.6),
            ("minimax/minimax-m3", 45.4),
            ("minimax/minimax-m2.7", 38.9),
            ("thinkingmachines/inkling", 42.3),
            ("thinkingmachines/inkling-small", 41.2),
            ("nvidia/nemotron-3-ultra-550b-a55b", 38.3),
        ];

        for (model, score) in seed_models {
            let entry = db.entry(model.to_string()).or_insert(ModelScore { score });
            if score > entry.score {
                entry.score = score;
            }
        }

        Self {
            scores: Arc::new(RwLock::new(db)),
        }
    }

    pub fn normalize_model_id(raw_id: &str) -> String {
        let mut id = raw_id.to_lowercase();

        // Handle Google AI Studio prefix (models/...)
        if let Some(stripped) = id.strip_prefix("models/") {
            id = format!("google/{}", stripped);
        }

        // Map Ollama Gemma4 tags to registered benchmark scores
        if id.starts_with("gemma4:") || id.starts_with("gemma-4:") {
            let tag = id.split(':').nth(1).unwrap_or("").trim_end_matches(":free");
            let mapped = match tag {
                "e2b" => "google/gemma-4-e2b-it",
                "e4b" => "google/gemma-4-e4b-it",
                "12b" => "google/gemma-4-12b-it",
                "26b" => "google/gemma-4-26b-a4b-it",
                "31b" => "google/gemma-4-31b-it",
                _ => "",
            };
            if !mapped.is_empty() {
                return mapped.to_string();
            }
        }

        // Map Ollama Gemma2 tags
        if id.starts_with("gemma2:") || id.starts_with("gemma-2:") {
            let tag = id.split(':').nth(1).unwrap_or("").trim_end_matches(":free");
            let mapped = match tag {
                "2b" => "google/gemma-2-2b-it",
                "9b" => "google/gemma-2-9b-it",
                "27b" => "google/gemma-2-27b-it",
                _ => "",
            };
            if !mapped.is_empty() {
                return mapped.to_string();
            }
        }

        // Map Ollama Llama tags
        if id.starts_with("llama3.3:") || id.starts_with("llama-3.3:") {
            return "meta-llama/llama-3.3-70b-instruct".to_string();
        }
        if id.starts_with("llama3.1:") || id.starts_with("llama-3.1:") {
            let tag = id.split(':').nth(1).unwrap_or("");
            return if tag.starts_with("70b") {
                "meta-llama/llama-3.1-70b-instruct".to_string()
            } else if tag.starts_with("405b") {
                "meta-llama/llama-3.1-405b-instruct".to_string()
            } else {
                "meta-llama/llama-3.1-8b-instruct".to_string()
            };
        }
        if id.starts_with("llama3.2:") || id.starts_with("llama-3.2:") {
            let tag = id.split(':').nth(1).unwrap_or("");
            return if tag.starts_with("1b") {
                "meta-llama/llama-3.2-1b-instruct".to_string()
            } else {
                "meta-llama/llama-3.2-3b-instruct".to_string()
            };
        }
        if id.starts_with("deepseek-r1:") {
            return "deepseek/deepseek-r1".to_string();
        }
        if id.starts_with("qwen2.5:") || id.starts_with("qwen-2.5:") {
            let tag = id.split(':').nth(1).unwrap_or("");
            return if tag.starts_with("72b") {
                "qwen/qwen-2.5-72b-instruct".to_string()
            } else if tag.starts_with("32b") {
                "qwen/qwen-2.5-coder-32b-instruct".to_string()
            } else if tag.starts_with("14b") {
                "qwen/qwen-2.5-14b-instruct".to_string()
            } else {
                "qwen/qwen-2.5-7b-instruct".to_string()
            };
        }

        // Strip OpenRouter tier suffixes like :free, :nitro, :extended
        if let Some(base) = id.split(':').next() {
            id = base.to_string();
        }

        // Auto-prefix well-known families if provider is omitted
        if !id.contains('/') {
            if id.starts_with("gemini-") || id.starts_with("gemma-") {
                id = format!("google/{}", id);
            } else if id.starts_with("claude-") {
                id = format!("anthropic/{}", id);
            } else if id.starts_with("gpt-")
                || id.starts_with("o1")
                || id.starts_with("o3")
                || id.starts_with("o4")
                || id.starts_with("o5")
            {
                id = format!("openai/{}", id);
            } else if id.starts_with("llama-") {
                id = format!("meta-llama/{}", id);
            } else if id.starts_with("deepseek-") {
                id = format!("deepseek/{}", id);
            } else if id.starts_with("qwen-") || id.starts_with("qwen") {
                id = format!("qwen/{}", id);
            } else if id.starts_with("mistral-") || id.starts_with("codestral") {
                id = format!("mistralai/{}", id);
            }
        }

        id
    }

    pub fn get_score(&self, model_id: &str) -> f32 {
        let lookup_id = model_id.trim_end_matches(":free");
        let normalized = Self::normalize_model_id(lookup_id);
        let guard = self.scores.read().unwrap();

        // 1. Exact match on normalized ID
        if let Some(s) = guard.get(&normalized) {
            return s.score;
        }

        // 2. Exact match on raw lookup ID
        if let Some(s) = guard.get(lookup_id) {
            return s.score;
        }

        // 3. Exact match against normalized registry keys
        for (k, v) in guard.iter() {
            let k_norm = Self::normalize_model_id(k);
            if k_norm == normalized {
                return v.score;
            }
        }

        // 4. Strip common version/date/channel suffixes (-latest, -preview, -001, -exp)
        let stripped_norm = normalized
            .trim_end_matches("-latest")
            .trim_end_matches("-preview")
            .trim_end_matches("-001");
        if stripped_norm != normalized {
            if let Some(s) = guard.get(stripped_norm) {
                return s.score;
            }
            for (k, v) in guard.iter() {
                let k_norm = Self::normalize_model_id(k);
                if k_norm == stripped_norm {
                    return v.score;
                }
            }
        }

        // 5. Provider-agnostic matching: if query has no provider prefix or matches key suffix
        let bare_name = normalized.rsplit('/').next().unwrap_or(&normalized);
        let stripped_bare = stripped_norm.rsplit('/').next().unwrap_or(stripped_norm);
        for (k, v) in guard.iter() {
            let k_bare = k.rsplit('/').next().unwrap_or(k);
            if k_bare == bare_name || k_bare == stripped_bare {
                return v.score;
            }
        }

        // 6. Fuzzy match: If the query is "minimax/minimax-m3", it should match "minimax/minimax-m3-20260531"
        for (k, v) in guard.iter() {
            let k_norm = Self::normalize_model_id(k);
            if k_norm.starts_with(&normalized)
                && (k_norm.len() == normalized.len()
                    || k_norm.as_bytes().get(normalized.len()) == Some(&b'-'))
                {
                    return v.score;
                }
        }

        // 7. Reverse fuzzy match: If query has date suffix "google/gemma-4-31b-it-20260402", matches "google/gemma-4-31b-it"
        for (k, v) in guard.iter() {
            let k_norm = Self::normalize_model_id(k);
            if normalized.starts_with(&k_norm)
                && (normalized.len() == k_norm.len()
                    || normalized.as_bytes().get(k_norm.len()) == Some(&b'-'))
                {
                    return v.score;
                }
        }

        // 8. Family heuristic fallbacks: ensure newly released frontier/flash models never get left on the floor
        if normalized.starts_with("google/gemini-") {
            if normalized.contains("-pro") || normalized.ends_with("/gemini-pro") {
                return 85.0;
            }
            if normalized.contains("-flash-lite") || normalized.ends_with("/gemini-flash-lite") {
                return 64.0;
            }
            if normalized.contains("-flash") || normalized.ends_with("/gemini-flash") {
                return 72.0;
            }
            return 70.0;
        }
        if normalized.starts_with("google/gemma-") {
            if normalized.contains("31b") || normalized.contains("27b") {
                return 62.0;
            }
            if normalized.contains("26b") || normalized.contains("12b") || normalized.contains("9b") {
                return 52.0;
            }
            return 40.0;
        }
        if normalized.starts_with("anthropic/claude-") {
            if normalized.contains("opus") {
                return 88.0;
            }
            if normalized.contains("sonnet") {
                return 85.0;
            }
            if normalized.contains("haiku") {
                return 60.0;
            }
            return 75.0;
        }
        if normalized.starts_with("openai/") {
            let bare = normalized.trim_start_matches("openai/");
            if bare.starts_with("gpt-")
                || bare.starts_with("o1")
                || bare.starts_with("o3")
                || bare.starts_with("o4")
                || bare.starts_with("o5")
            {
                if bare.contains("mini") || bare.contains("nano") {
                    return 64.0;
                }
                if bare.starts_with("o1")
                    || bare.starts_with("o3")
                    || bare.starts_with("o4")
                    || bare.starts_with("o5")
                    || bare.contains("-pro")
                {
                    return 86.0;
                }
                return 80.0;
            }
        }
        if normalized.starts_with("deepseek/") {
            if normalized.contains("-r1") || normalized.contains("-r2") || normalized.contains("reasoner") {
                return 88.0;
            }
            if normalized.contains("chat") || normalized.contains("-v3") || normalized.contains("-v4") {
                return 80.0;
            }
            return 72.0;
        }
        if normalized.starts_with("meta-llama/llama-") {
            if normalized.contains("405b") || normalized.contains("behemoth") || normalized.contains("maverick") {
                return 82.0;
            }
            if normalized.contains("70b") || normalized.contains("scout") {
                return 72.0;
            }
            if normalized.contains("8b") || normalized.contains("11b") {
                return 52.0;
            }
            return 55.0;
        }
        if normalized.starts_with("qwen/") {
            if normalized.contains("coder") {
                return 74.0;
            }
            if normalized.contains("72b") || normalized.contains("110b") || normalized.contains("235b") || normalized.contains("max") {
                return 78.0;
            }
            if normalized.contains("32b") {
                return 72.0;
            }
            return 58.0;
        }
        if normalized.starts_with("mistralai/") {
            if normalized.contains("large") {
                return 78.0;
            }
            if normalized.contains("codestral") {
                return 72.0;
            }
            return 58.0;
        }

        // Return 0.0 for unbenchmarked models so they fall below proven models
        0.0
    }

    #[allow(dead_code)]
    pub fn sort_models_by_intelligence<T, F>(&self, models: &mut [T], id_extractor: F)
    where
        F: Fn(&T) -> &str,
    {
        models.sort_by(|a, b| {
            let score_a = self.get_score(id_extractor(a));
            let score_b = self.get_score(id_extractor(b));
            score_b
                .partial_cmp(&score_a)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }

    pub fn update_scores(&self, new_scores: HashMap<String, ModelScore>) {
        if let Ok(mut guard) = self.scores.write() {
            for (k, v) in new_scores {
                if v.score.is_finite() && v.score > 0.0 {
                    let entry = guard.entry(k).or_insert(ModelScore { score: v.score });
                    if v.score != entry.score {
                        entry.score = v.score;
                    }
                }
            }
        }
    }
}

pub fn strip_benchmark_date_suffix(slug: &str) -> Option<&str> {
    if slug.len() > 9 {
        let idx = slug.len() - 9;
        if slug.is_char_boundary(idx) {
            let suffix = &slug[idx..];
            if suffix.starts_with('-') && suffix[1..].chars().all(|c| c.is_ascii_digit()) {
                return Some(&slug[..idx]);
            }
        }
    }
    if slug.len() > 11 {
        let idx = slug.len() - 11;
        if slug.is_char_boundary(idx) {
            let suffix = &slug[idx..];
            let parts: Vec<&str> = suffix.split('-').collect();
            if parts.len() == 4
                && parts[0].is_empty()
                && parts[1].len() == 4 && parts[1].chars().all(|c| c.is_ascii_digit())
                && parts[2].len() == 2 && parts[2].chars().all(|c| c.is_ascii_digit())
                && parts[3].len() == 2 && parts[3].chars().all(|c| c.is_ascii_digit())
            {
                return Some(&slug[..idx]);
            }
        }
    }
    None
}

pub fn parse_openrouter_benchmarks_json(json: &serde_json::Value) -> HashMap<String, ModelScore> {
    fn insert_max(scores: &mut HashMap<String, ModelScore>, key: &str, score: f32) {
        if let Some(existing) = scores.get_mut(key) {
            if score > existing.score {
                existing.score = score;
            }
        } else {
            scores.insert(key.to_string(), ModelScore { score });
        }
    }

    let mut scores = HashMap::new();
    if let Some(data) = json.get("data").and_then(|d| d.as_array()) {
        let mut temp_scores: HashMap<String, Vec<f32>> = HashMap::new();
        for item in data {
            if let Some(slug) = item.get("model_permaslug").and_then(|s| s.as_str()) {
                if let Some(ii) = item.get("intelligence_index").and_then(|v| v.as_f64()) {
                    let val = ii as f32;
                    if val.is_finite() && (0.0..=200.0).contains(&val) {
                        temp_scores.entry(slug.to_string()).or_default().push(val);
                    }
                }
            }
        }

        for (slug, vals) in temp_scores {
            if vals.is_empty() {
                continue;
            }
            let avg = vals.iter().sum::<f32>() / (vals.len() as f32);
            if avg >= 30.0 {
                insert_max(&mut scores, &slug, avg);
                if let Some(stripped) = strip_benchmark_date_suffix(&slug) {
                    insert_max(&mut scores, stripped, avg);
                    if let Some(bare) = stripped.split('/').nth(1) {
                        insert_max(&mut scores, bare, avg);
                    }
                }
                if let Some(bare) = slug.split('/').nth(1) {
                    insert_max(&mut scores, bare, avg);
                }
            }
        }
    }
    scores
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_model_id_google_prefix() {
        assert_eq!(
            ModelIntelligenceRegistry::normalize_model_id("models/gemini-2.5-flash"),
            "google/gemini-2.5-flash"
        );
        assert_eq!(
            ModelIntelligenceRegistry::normalize_model_id("MODELS/GEMINI-PRO"),
            "google/gemini-pro"
        );
    }

    #[test]
    fn test_normalize_model_id_strip_colon_suffixes() {
        assert_eq!(
            ModelIntelligenceRegistry::normalize_model_id("anthropic/claude-3.5-sonnet:free"),
            "anthropic/claude-3.5-sonnet"
        );
        assert_eq!(
            ModelIntelligenceRegistry::normalize_model_id("google/gemma-4-26b-a4b-it:free"),
            "google/gemma-4-26b-a4b-it"
        );
        assert_eq!(
            ModelIntelligenceRegistry::normalize_model_id("google/gemma-4-31b-it:free"),
            "google/gemma-4-31b-it"
        );
        assert_eq!(
            ModelIntelligenceRegistry::normalize_model_id(
                "meta-llama/llama-3.3-70b-instruct:nitro"
            ),
            "meta-llama/llama-3.3-70b-instruct"
        );
    }

    #[test]
    fn test_normalize_model_id_ollama_gemma4() {
        assert_eq!(
            ModelIntelligenceRegistry::normalize_model_id("gemma4:e2b"),
            "google/gemma-4-e2b-it"
        );
        assert_eq!(
            ModelIntelligenceRegistry::normalize_model_id("gemma4:e4b"),
            "google/gemma-4-e4b-it"
        );
        assert_eq!(
            ModelIntelligenceRegistry::normalize_model_id("gemma4:12b"),
            "google/gemma-4-12b-it"
        );
        assert_eq!(
            ModelIntelligenceRegistry::normalize_model_id("gemma4:26b"),
            "google/gemma-4-26b-a4b-it"
        );
        assert_eq!(
            ModelIntelligenceRegistry::normalize_model_id("gemma4:31b"),
            "google/gemma-4-31b-it"
        );
        assert_eq!(
            ModelIntelligenceRegistry::normalize_model_id("GEMMA-4:E2B"),
            "google/gemma-4-e2b-it"
        );
    }

    #[test]
    fn test_registry_fuzzy_matching_and_scoring() {
        let registry = ModelIntelligenceRegistry {
            scores: Arc::new(RwLock::new(HashMap::new())),
        };

        let mut test_scores = HashMap::new();
        test_scores.insert(
            "anthropic/claude-3.5-sonnet".to_string(),
            ModelScore { score: 92.5 },
        );
        test_scores.insert(
            "google/gemma-4-26b-a4b-it".to_string(),
            ModelScore { score: 78.4 },
        );
        test_scores.insert(
            "google/gemma-4-31b-it".to_string(),
            ModelScore { score: 81.2 },
        );
        test_scores.insert(
            "minimax/minimax-m3-20260531".to_string(),
            ModelScore { score: 85.0 },
        );
        registry.update_scores(test_scores);

        // Exact match with suffix stripped
        assert_eq!(registry.get_score("anthropic/claude-3.5-sonnet:free"), 92.5);
        assert_eq!(registry.get_score("google/gemma-4-26b-a4b-it:free"), 78.4);
        assert_eq!(registry.get_score("google/gemma-4-31b-it:free"), 81.2);

        // Fuzzy match on prefix with dash
        assert_eq!(registry.get_score("minimax/minimax-m3"), 85.0);

        // Unknown model returns 0.0
        assert_eq!(registry.get_score("unrecognized/custom-model"), 0.0);
    }

    #[test]
    fn test_sort_models_by_intelligence() {
        let registry = ModelIntelligenceRegistry {
            scores: Arc::new(RwLock::new(HashMap::new())),
        };

        let mut test_scores = HashMap::new();
        test_scores.insert("model-high".to_string(), ModelScore { score: 98.0 });
        test_scores.insert("model-mid".to_string(), ModelScore { score: 75.0 });
        test_scores.insert("model-low".to_string(), ModelScore { score: 40.0 });
        registry.update_scores(test_scores);

        let mut models = vec!["model-low", "model-high", "model-mid", "model-unknown"];
        registry.sort_models_by_intelligence(&mut models, |m| m);

        assert_eq!(
            models,
            vec!["model-high", "model-mid", "model-low", "model-unknown"]
        );
    }

    #[test]
    fn test_dual_id_mapping_and_free_model_score_resolution() {
        // Mock OpenRouter API response payload containing :free endpoints
        let openrouter_json = serde_json::json!({
            "data": [
                {
                    "id": "google/gemma-4-31b-it:free",
                    "pricing": {
                        "prompt": "0",
                        "completion": "0"
                    },
                    "supported_parameters": ["tools", "tool_choice"]
                },
                {
                    "id": "google/gemma-4-26b-a4b-it:free",
                    "pricing": {
                        "prompt": "0",
                        "completion": "0"
                    },
                    "supported_parameters": ["tools"]
                }
            ]
        });

        // Initialize registry with base model scores
        let registry = ModelIntelligenceRegistry {
            scores: Arc::new(RwLock::new(HashMap::new())),
        };
        let mut base_scores = HashMap::new();
        base_scores.insert(
            "google/gemma-4-31b-it".to_string(),
            ModelScore { score: 63.2 },
        );
        base_scores.insert(
            "google/gemma-4-26b-a4b-it".to_string(),
            ModelScore { score: 56.2 },
        );
        registry.update_scores(base_scores);

        let models = openrouter_json["data"].as_array().unwrap();
        let mut mapped_results = Vec::new();

        for m in models {
            let inference_id = m.get("id").unwrap().as_str().unwrap();
            let lookup_id = inference_id.trim_end_matches(":free");
            let score = registry.get_score(lookup_id);

            mapped_results.push((inference_id.to_string(), score));
        }

        // 1. Assert inference IDs strictly preserve the original :free suffix for LLM routing
        assert_eq!(mapped_results[0].0, "google/gemma-4-31b-it:free");
        assert_eq!(mapped_results[1].0, "google/gemma-4-26b-a4b-it:free");

        // 2. Assert that attached scores are strictly > 0.0, mapped directly from the base models
        assert!(
            mapped_results[0].1 > 0.0,
            "Score for {} was 0.0, expected > 0.0",
            mapped_results[0].0
        );
        assert_eq!(mapped_results[0].1, 63.2);

        assert!(
            mapped_results[1].1 > 0.0,
            "Score for {} was 0.0, expected > 0.0",
            mapped_results[1].0
        );
        assert_eq!(mapped_results[1].1, 56.2);
    }

    #[test]
    fn test_expanded_model_scoring_and_unprefixed_resolution() {
        // Test that global registry resolves scores for active Google models and aliases
        assert_eq!(MODEL_REGISTRY.get_score("models/gemini-3.1-pro-preview"), 88.0);
        assert_eq!(MODEL_REGISTRY.get_score("models/gemini-3.8-flash"), 78.0);
        assert_eq!(MODEL_REGISTRY.get_score("gemini-3.8-flash"), 78.0);
        assert_eq!(MODEL_REGISTRY.get_score("gemini-3.6-flash"), 76.0);
        assert_eq!(MODEL_REGISTRY.get_score("models/gemini-pro-latest"), 88.0);
        assert_eq!(MODEL_REGISTRY.get_score("models/gemini-flash-latest"), 76.0);
        assert_eq!(MODEL_REGISTRY.get_score("gemini-1.5-flash-latest"), 65.0);
        assert_eq!(MODEL_REGISTRY.get_score("google/gemini-2.0-flash"), 70.0);
        assert_eq!(MODEL_REGISTRY.get_score("llama3.1:8b"), 52.0);
        assert_eq!(MODEL_REGISTRY.get_score("gemma2:9b"), 52.0);
        assert_eq!(MODEL_REGISTRY.get_score("deepseek-r1:8b"), 89.0);
    }

    #[test]
    fn test_family_heuristics_and_qwen_scaling() {
        // Unseeded future models must resolve via family heuristics, never returning 0.0
        assert_eq!(MODEL_REGISTRY.get_score("models/gemini-4.0-flash"), 72.0);
        assert_eq!(MODEL_REGISTRY.get_score("models/gemini-4.0-pro"), 85.0);
        assert_eq!(MODEL_REGISTRY.get_score("models/gemini-4.0-flash-lite"), 64.0);

        // Qwen2.5 parameter size resolution
        assert_eq!(MODEL_REGISTRY.get_score("qwen2.5:72b"), 76.0);
        assert_eq!(MODEL_REGISTRY.get_score("qwen2.5:32b"), 74.0);
        assert_eq!(MODEL_REGISTRY.get_score("qwen2.5:14b"), 62.0);
        assert_eq!(MODEL_REGISTRY.get_score("qwen2.5:7b"), 50.0);
    }
}
