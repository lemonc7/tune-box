pub(crate) fn non_blank(value: &str, _context: &()) -> garde::Result {
    if value.trim().is_empty() {
        Err(garde::Error::new("不能为空或只包含空白字符"))
    } else {
        Ok(())
    }
}
