pub mod academic;
pub mod assessment;
pub mod classroom;
pub mod files;
pub mod time;

use lmspec::common::v1::{Content, ContentBlock, TextContent, TextFormat, content_block::Block};

pub(crate) fn html(body: Option<&str>) -> Option<Content> {
    let body = body.filter(|s| !s.trim().is_empty())?;
    Some(Content {
        blocks: vec![ContentBlock {
            block: Some(Block::Text(TextContent {
                format: TextFormat::Html as i32,
                body: body.to_owned(),
            })),
        }],
    })
}
