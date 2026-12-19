use super::*;

#[test]
fn every_saved_avatar_id_has_distinct_artwork() {
    let mut outlines = Vec::new();
    for variant in AvatarVariant::ALL {
        assert_eq!(AvatarVariant::from_id(variant.id()), variant);
        let artwork = Artwork::for_variant(variant);
        let expected_layers = if matches!(variant, AvatarVariant::Cat | AvatarVariant::Fox) {
            2
        } else {
            1
        };
        assert_eq!(artwork.layers.len(), expected_layers);
        let outline = &artwork.layers[0].0;
        assert!(!outlines.contains(&outline));
        outlines.push(outline);
    }
}
