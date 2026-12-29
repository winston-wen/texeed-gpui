
impl Geometry {
    pub(crate) fn list_block_layout(&self) -> serde_json::Value {
        let rect = |b: Bounds<Pixels>| {
            [f32::from(b.left()), f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height)]
        };
        serde_json::json!({
            "table": self.cells.borrow().iter().find(|h|h.row==0 && h.col==0).map(|h|rect(h.bounds)),
            "formula":self.formulas.borrow().first().map(|h|rect(h.bounds)),
            "image":self.pictures.borrow().first().map(|h|rect(h.bounds)),
        })
    }
}
