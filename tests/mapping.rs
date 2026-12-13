use corvus::{blackbaud::models::Context, identity::Identity, mapping::academic};

#[test]
fn maps_blackbaud_section() {
    let context: Context = serde_json::from_value(serde_json::json!({
        "UserInfo": {
            "UserId": "7"
        },
        "Groups": [{
            "GroupName": "Mathematics",
            "SectionId": 11,
            "LeadSectionId": "10",
            "Category": "Mathematics"
        }]
    }))
    .unwrap();

    let identity = Identity::new("test-school").unwrap();
    let group = &context.groups[0];

    let section = academic::section(&identity, group).unwrap();
    let course = academic::course(&identity, group).unwrap();

    assert_eq!(section.title, "Mathematics");
    assert_eq!(section.course, course.metadata.unwrap().r#ref);

    assert_eq!(section.metadata.unwrap().r#ref.unwrap().resource_id, "11",);
}
