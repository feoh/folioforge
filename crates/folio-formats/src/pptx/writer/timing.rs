//! Animation that shows the items of incremental lists one at a time.
use std::fmt::Write as _;

/// Paragraphs of one shape that appear on a click, by their position in it.
pub(super) struct AnimatedShape {
    pub(super) shape_id: String,
    pub(super) paragraphs: Vec<usize>,
}

pub(super) fn timing(shapes: &[AnimatedShape]) -> String {
    if shapes.is_empty() {
        return String::new();
    }
    let mut steps = String::new();
    // The two enclosing time nodes have the first numbers.
    let mut id = 3;
    for shape in shapes {
        for paragraph in &shape.paragraphs {
            let _ = write!(
                steps,
                concat!(
                    "<p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\" /></p:stCondLst><p:childTnLst>",
                    "<p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\" /></p:stCondLst><p:childTnLst>",
                    "<p:par><p:cTn id=\"{}\" presetID=\"1\" presetClass=\"entr\" presetSubtype=\"0\" fill=\"hold\" grpId=\"0\" nodeType=\"clickEffect\"><p:stCondLst><p:cond delay=\"0\" /></p:stCondLst><p:childTnLst>",
                    "<p:set><p:cBhvr><p:cTn id=\"{}\" dur=\"1\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\" /></p:stCondLst></p:cTn>",
                    "<p:tgtEl><p:spTgt spid=\"{}\"><p:txEl><p:pRg st=\"{}\" end=\"{}\" /></p:txEl></p:spTgt></p:tgtEl>",
                    "<p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val=\"visible\" /></p:to></p:set>",
                    "</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>",
                ),
                id,
                id + 1,
                id + 2,
                id + 3,
                shape.shape_id,
                paragraph,
                paragraph
            );
            id += 4;
        }
    }
    let builds: String = shapes
        .iter()
        .map(|shape| {
            format!(
                "<p:bldP spid=\"{}\" grpId=\"0\" uiExpand=\"1\" build=\"p\" />",
                shape.shape_id
            )
        })
        .collect();
    format!(
        "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst><p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{steps}</p:childTnLst></p:cTn><p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt /></p:tgtEl></p:cond></p:prevCondLst><p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt /></p:tgtEl></p:cond></p:nextCondLst></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst><p:bldLst>{builds}</p:bldLst></p:timing>"
    )
}
