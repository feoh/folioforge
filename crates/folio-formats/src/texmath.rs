//! Math conversions between TeX, MathML and document inlines.
pub struct MathmlNode {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<MathmlNode>,
}
pub fn mathml_to_tex(_: &MathmlNode) -> Result<String, String> {
    Err(String::new())
}
