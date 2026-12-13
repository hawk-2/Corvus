use lmspec::common::v1::{PageRequest, PageResponse};

use crate::error::{Error, Result};

pub const MAX_PAGE_SIZE: usize = 1000;

pub fn complete_page<T>(
    items: Vec<T>,
    request: Option<PageRequest>,
) -> Result<(Vec<T>, PageResponse)> {
    let request = request.unwrap_or_default();

    if request.page_token.is_some() {
        return Err(Error::InvalidRequest(
            "Continuation tokens are not supported".into(),
        ));
    }

    let limit = request
        .page_size
        .map(|n| n as usize)
        .unwrap_or(MAX_PAGE_SIZE);

    if limit == 0 || limit > MAX_PAGE_SIZE {
        return Err(Error::InvalidRequest("Invalid page size".into()));
    }

    if items.len() > limit {
        return Err(Error::Unsupported(
            "Paginated responses are not yet supported".into(),
        ));
    }

    let total = items.len() as u64;

    Ok((
        items,
        PageResponse {
            next_page_token: None,
            total_size: Some(total),
        },
    ))
}
