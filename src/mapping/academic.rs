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

use lmspec::academic::v1::{Enrollment, EnrollmentRole, User};

use crate::{
    blackbaud::models::extras::{Person, RosterMember},
    identity::composite,
};

pub fn user(identity: &Identity, row: Person) -> User {
    User {
        metadata: Some(identity.metadata(ResourceKind::User, row.user_id)),
        display_name: row.name,
        given_name: row.given_name,
        family_name: row.family_name,
        ..Default::default()
    }
}

pub fn enrollment(identity: &Identity, row: RosterMember) -> Option<Enrollment> {
    let role = if row
        .teacher_type
        .as_ref()
        .is_some_and(|role| !role.trim().is_empty())
    {
        EnrollmentRole::Instructor
    } else if row
        .enrollment_type
        .as_deref()
        .is_some_and(|role| role.eq_ignore_ascii_case("student"))
    {
        EnrollmentRole::Student
    } else {
        return None;
    };
    Some(Enrollment {
        metadata: Some(identity.metadata(
            ResourceKind::Enrollment,
            composite(row.section_id, row.user_id),
        )),
        section: Some(identity.reference(ResourceKind::Section, row.section_id)),
        user: Some(identity.reference(ResourceKind::User, row.user_id)),
        roles: vec![role as i32],
        ..Default::default()
    })
}

pub fn term(
    identity: &Identity,
    row: crate::blackbaud::models::extras::MarkingPeriod,
) -> lmspec::academic::v1::AcademicTerm {
    use lmspec::academic::v1::{AcademicTerm, TermKind};
    AcademicTerm {
        metadata: Some(identity.metadata(
            ResourceKind::Term,
            composite(row.section_id, row.marking_period_id),
        )),
        name: row.marking_period_description,
        kind: TermKind::GradingPeriod as i32,
        ..Default::default()
    }
}
