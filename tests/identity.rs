use corvus::identity::Identity;
use lmspec::common::v1::ResourceKind;

#[test]
fn identity_roundtrip() {
    let identity = Identity::new("test-school").unwrap();

    let reference = identity.reference(ResourceKind::Assignment, 12345);

    assert_eq!(reference.provider_id, "blackbaud");
    assert_eq!(reference.instance_id, "test-school");
    assert_eq!(reference.resource_id, "12345");

    assert_eq!(
        identity
            .validate(&reference, ResourceKind::Assignment,)
            .unwrap(),
        "12345",
    );
}

#[test]
fn rejects_cross_instance_reference() {
    let a = Identity::new("school-a").unwrap();
    let b = Identity::new("school-b").unwrap();

    let reference = a.reference(ResourceKind::Section, 42);

    assert!(b.validate(&reference, ResourceKind::Section).is_err());
}

#[test]
fn rejects_wrong_resource_kind() {
    let identity = Identity::new("test-school").unwrap();
    let reference = identity.reference(ResourceKind::User, 42);

    assert!(
        identity
            .validate(&reference, ResourceKind::Section)
            .is_err()
    );
}

#[test]
fn composite_ids_preserve_component_boundaries() {
    use corvus::identity::composite;
    assert_eq!(composite(12, 3), "12:3");
    assert_ne!(composite(12, 3), composite(1, 23));
    assert_ne!(composite(12, 3), composite(3, 12));
}
