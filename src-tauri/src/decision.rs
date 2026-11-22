//! Lazy process-wide Jev decision model manager for Coqui's Scheme API (`model:believes`, `model:relevant?`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use teke::{Backend, DecisionConfig, DecisionModel, DecisionResult, Question};

pub const DEFAULT_DECISION_MODEL: &str = "Jev-Style-2B-Decision-v4-Q8_0.gguf";
pub const DEFAULT_GPU_LAYERS: i32 = 999;

static BACKEND: OnceLock<Backend> = OnceLock::new();
static CACHED: Mutex<Option<Loaded>> = Mutex::new(None);
static STATE_STACK: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn push_state(s: String) {
    if let Ok(mut st) = STATE_STACK.lock() {
        st.push(s);
    }
}

pub fn pop_state() {
    if let Ok(mut st) = STATE_STACK.lock() {
        st.pop();
    }
}

pub fn current_state() -> Option<String> {
    STATE_STACK.lock().ok().and_then(|st| st.last().cloned())
}

struct Loaded {
    path: PathBuf,
    gpu_layers: i32,
    model: Arc<DecisionModel>,
}

/// Threshold or band filter for `:score` in `(model:believes ... :score ...)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScoreBound {
    /// Single lower bound: `p >= min`.
    Min(f64),
    /// Range bound: `min <= p <= max` (when `inclusive`) or `min < p < max` (when `!inclusive`).
    Range { min: f64, max: f64, inclusive: bool },
}

impl ScoreBound {
    pub fn matches(&self, p: f64) -> bool {
        if !p.is_finite() {
            return false;
        }
        match *self {
            ScoreBound::Min(min) => p >= min,
            ScoreBound::Range { min, max, inclusive } => {
                if inclusive {
                    p >= min && p <= max
                } else {
                    p > min && p < max
                }
            }
        }
    }
}

/// Resolve a decision model setting (filename, relative name, or path with optional `~`) to a `.gguf` path.
pub fn resolve_model_path(spec: &str) -> PathBuf {
    let trimmed = spec.trim();
    let home = std::env::var("HOME").unwrap_or_default();
    let models_dir = PathBuf::from(&home).join("Models");
    if trimmed.is_empty() {
        return models_dir.join(DEFAULT_DECISION_MODEL);
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return PathBuf::from(&home).join(rest);
    }
    let p = PathBuf::from(trimmed);
    if p.is_absolute() || p.is_file() {
        return p;
    }
    let in_models = models_dir.join(trimmed);
    if in_models.is_file() {
        return in_models;
    }
    if !trimmed.ends_with(".gguf") {
        let with_ext = models_dir.join(format!("{trimmed}.gguf"));
        if with_ext.is_file() {
            return with_ext;
        }
    }
    in_models
}

fn load_model(path: &Path, gpu_layers: i32) -> Result<Arc<DecisionModel>, String> {
    let _ = BACKEND.get_or_init(Backend::init);
    let mut guard = CACHED.lock().map_err(|_| "decision model lock poisoned".to_string())?;
    if let Some(ref loaded) = *guard {
        if loaded.path == path && loaded.gpu_layers == gpu_layers {
            return Ok(Arc::clone(&loaded.model));
        }
    }
    let mut cfg = DecisionConfig::new(path);
    cfg.n_gpu_layers = gpu_layers;
    let model = Arc::new(
        DecisionModel::load(cfg)
            .map_err(|e| format!("failed to load decision model `{}`: {e}", path.display()))?,
    );
    *guard = Some(Loaded {
        path: path.to_path_buf(),
        gpu_layers,
        model: Arc::clone(&model),
    });
    Ok(model)
}

/// Score one or more questions against `state` using the configured (or default) Jev v4 model.
pub fn decide_many(
    model_spec: &str,
    gpu_layers: i32,
    state: &str,
    questions: &[Question],
    temperature: Option<f64>,
) -> Result<Vec<DecisionResult>, String> {
    let path = resolve_model_path(model_spec);
    let model = load_model(&path, gpu_layers)?;
    model
        .decide_many_with_temperature(state, questions, temperature)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_bound_matches_min_and_inclusive_or_exclusive_ranges() {
        assert!(ScoreBound::Min(0.85).matches(0.85));
        assert!(ScoreBound::Min(0.85).matches(0.99));
        assert!(!ScoreBound::Min(0.85).matches(0.849));

        let inc = ScoreBound::Range { min: 0.15, max: 0.85, inclusive: true };
        assert!(inc.matches(0.15));
        assert!(inc.matches(0.50));
        assert!(inc.matches(0.85));
        assert!(!inc.matches(0.14));
        assert!(!inc.matches(0.86));

        let exc = ScoreBound::Range { min: 0.15, max: 0.85, inclusive: false };
        assert!(!exc.matches(0.15));
        assert!(exc.matches(0.50));
        assert!(!exc.matches(0.85));
    }

    #[test]
    fn resolve_model_path_defaults_to_home_models_jev_v4() {
        let p = resolve_model_path("");
        assert!(p.ends_with("Models/Jev-Style-2B-Decision-v4-Q8_0.gguf"), "{}", p.display());
    }

    #[test]
    fn scheme_model_believes_and_relevant_end_to_end() {
        let path = resolve_model_path("");
        if !path.is_file() {
            eprintln!("skipping live Scheme decision test: {} not found", path.display());
            return;
        }
        let conn = crate::db::open_scratch().unwrap();
        let vault = crate::note::ConnVault::new(&conn);

        // 1. Noul with :score threshold -> #t
        let cal = crate::script::eval(
            r#"(model:believes "Is attendance for this meeting likely to be low?"
                 :state "{\"app\": \"Calendar\", \"event\": \"Team sync\", \"invitees\": 14, \"accepted\": 3}"
                 :score 0.80)"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(cal, crate::script::Shown::Text("#true".into()));

        // 2. Choice with :given pairs -> plist starting with "ask_user" when filtered by :score 0.55
        let choice = crate::script::eval(
            r#"(car (model:believes "What should the assistant do next?"
                 :state "The user said: 'Write a reply to Bob with the Q3 report attached, but let me check it before it goes out.' The draft is written and the report is attached."
                 :given '(("send" . "press Send now")
                          ("ask_user" . "ask the user to review the draft")
                          ("discard" . "delete the draft"))
                 :score 0.55))"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(choice, crate::script::Shown::Text("ask_user".into()));

        // 3. model:relevant? branching sugar: on-topic passes, off-topic returns #f
        let on_topic = crate::script::eval(
            r#"(if (model:relevant? "Local grocery store announces 50% off fresh produce and dairy this weekend."
                     :topics '("news about trump" "crypto currency scandal" "grocery deals")
                     :score 0.55)
                   "matched"
                   "nope")"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(on_topic, crate::script::Shown::Text("matched".into()));

        let off_topic = crate::script::eval(
            r#"(if (model:relevant? "How to prune rose bushes in early spring for healthier blooms."
                     :topics '("news about trump" "crypto currency scandal" "grocery deals")
                     :score 0.55)
                   "matched"
                   "nope")"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(off_topic, crate::script::Shown::Text("nope".into()));

        // 4. model:with-state shares cached state across multiple calls
        let with_state = crate::script::eval(
            r#"(model:with-state "{\"app\": \"Mail\", \"draft_to\": \"bob@example.com\", \"attachment\": \"Q3-report.pdf\", \"sent\": false}"
                 (list (model:believes "Has the email been sent?" :score 0.5)
                       (model:believes "Is a report attached to the draft?" :score 0.5)))"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(with_state, crate::script::Shown::Text("(#false #true)".into()));
        assert!(crate::decision::current_state().is_none());
    }
}
