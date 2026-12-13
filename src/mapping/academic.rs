use lmspec::{
    academic::v1::{Course, Section},
    common::v1::ResourceKind,
};

use crate::{
    blackbaud::models::Group,
    error::{Error, Result},
    identity::Identity,
};

pub fn course(identity: &Identity, group: &Group) -> Result<Course> {
    let lead = group
        .lead_section_id
        .ok_or_else(|| Error::InvalidResponse("Missing lead section ID".into()))?;

    Ok(Course {
        metadata: Some(identity.metadata(ResourceKind::Course, format!("synthetic:{lead}"))),
        title: group.group_name.clone(),
        subject: group.category.clone(),
        ..Default::default()
    })
}

pub fn section(identity: &Identity, group: &Group) -> Result<Section> {
    let lead = group
        .lead_section_id
        .ok_or_else(|| Error::InvalidResponse("Missing lead section ID".into()))?;

    let section_id = group.section_id.unwrap_or(lead);

    Ok(Section {
        metadata: Some(identity.metadata(ResourceKind::Section, section_id)),
        course: Some(identity.reference(ResourceKind::Course, format!("synthetic:{lead}"))),
        title: group.group_name.clone(),
        ..Default::default()
    })
}
