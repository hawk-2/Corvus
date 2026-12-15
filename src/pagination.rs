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
            ..Default::default()
        },
    ))
}

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use prost::Message;
use sha2::{Digest, Sha256};

use crate::adapter::Adapter;

pub(crate) fn page<T>(
    adapter: &Adapter,
    method: &str,
    query: &impl Message,
    request: Option<PageRequest>,
    mut items: Vec<(String, T)>,
) -> Result<(Vec<T>, PageResponse)> {
    let request = request.unwrap_or_default();
    let limit = request.page_size.map_or(MAX_PAGE_SIZE, |n| n as usize);
    if !(1..=MAX_PAGE_SIZE).contains(&limit) {
        return Err(Error::InvalidRequest("Invalid page size".into()));
    }

    let mut context = Sha256::new();
    for part in [
        adapter.config.instance_id.as_bytes(),
        method.as_bytes(),
        &query.encode_to_vec(),
    ] {
        context.update((part.len() as u64).to_be_bytes());
        context.update(part);
    }
    let context = context.finalize();
    let encode = |offset: u64| {
        let offset = offset.to_be_bytes();
        let mut hash = Sha256::new();
        hash.update(adapter.page_key.as_bytes());
        hash.update(context);
        hash.update(offset);
        let mut payload = [0; 40];
        payload[..8].copy_from_slice(&offset);
        payload[8..].copy_from_slice(&hash.finalize());
        URL_SAFE_NO_PAD.encode(payload)
    };

    items.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    if items.windows(2).any(|w| w[0].0 == w[1].0) {
        return Err(Error::InvalidResponse("Duplicate resource identity".into()));
    }
    let total = items.len();
    let start = if let Some(token) = request.page_token {
        let invalid = || Error::InvalidRequest("Invalid continuation token".into());
        if token.len() != 54 {
            return Err(invalid());
        }
        let data = URL_SAFE_NO_PAD.decode(&token).map_err(|_| invalid())?;
        let offset = u64::from_be_bytes(
            data.get(..8)
                .and_then(|b| b.try_into().ok())
                .ok_or_else(invalid)?,
        );
        let start = usize::try_from(offset).map_err(|_| invalid())?;
        if encode(offset) != token || start == 0 || start >= total {
            return Err(invalid());
        }
        start
    } else {
        0
    };
    let end = start.saturating_add(limit).min(total);
    Ok((
        items
            .into_iter()
            .skip(start)
            .take(limit)
            .map(|(_, value)| value)
            .collect(),
        PageResponse {
            next_page_token: (end < total).then(|| encode(end as u64)),
            total_size: Some(total as u64),
            ..Default::default()
        },
    ))
}
