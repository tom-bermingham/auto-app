pub mod ai_prompt;
pub mod ai_search;
pub mod asset_table;
pub mod fetch_data;
pub mod input_form;
mod provider;
pub mod publish;
pub mod ssrf;
pub mod template;
pub mod timer_app;
pub mod transform;

use auto_core::app_contract::AppRegistry;
use std::sync::Arc;

/// Register all 8 complete built-in apps.
pub fn build_app_registry() -> Arc<AppRegistry> {
    let mut reg = AppRegistry::new();
    reg.register(Arc::new(input_form::InputFormApp));
    reg.register(Arc::new(asset_table::AssetTableApp));
    reg.register(Arc::new(ai_search::AiSearchApp));
    reg.register(Arc::new(ai_prompt::AiPromptApp));
    reg.register(Arc::new(fetch_data::FetchDataApp));
    reg.register(Arc::new(transform::TransformDataApp));
    reg.register(Arc::new(publish::PublishFilesApp));
    reg.register(Arc::new(timer_app::TimerApp));
    Arc::new(reg)
}
