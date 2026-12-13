use lmspec::{
    assessment::v1::{Grade, GradeStatus, GradeValue, PointsGrade, grade_value::Value},
    common::v1::ResourceKind as Kind,
};

use crate::{
    blackbaud::models::extras::GradeRow,
    identity::{Identity, composite},
    mapping::html,
};

pub fn grade(identity: &Identity, row: &GradeRow) -> Option<Grade> {
    let exempt = row.exempt == Some(true);
    let status = if exempt {
        GradeStatus::Exempt
    } else if row.points.is_some() {
        // AssignmentPerformanceStudent is the student-visible gradebook.
        GradeStatus::Published
    } else if row.comment.as_ref().is_some_and(|s| !s.trim().is_empty()) {
        GradeStatus::Unspecified
    } else {
        return None;
    };
    let value = row.points.filter(|_| !exempt).map(|earned| GradeValue {
        value: Some(Value::Points(PointsGrade {
            earned,
            maximum: row.max_points.filter(|points| *points >= 0.0),
        })),
    });
    Some(Grade {
        metadata: Some(identity.metadata(
            Kind::Grade,
            composite(row.assignment_index_id, row.student_id),
        )),
        student: Some(identity.reference(Kind::User, row.student_id)),
        assignment: Some(identity.reference(Kind::Assignment, row.assignment_index_id)),
        section: Some(identity.reference(Kind::Section, row.section_id)),
        status: status as i32,
        value,
        counted: if exempt {
            Some(false)
        } else {
            row.include_cumulative_grade
        },
        feedback: html(row.comment.as_deref()),
        ..Default::default()
    })
}
