//! 双端异构类型（`export: d`）的类型单元格解析。
//!
//! 语法：`client::server`；空侧表示该侧不导出。`txt` 可替代任意一侧的类型，
//! 数组别名目前只做语法/兼容校验，实际数组 reader 由需求 1 单独实现。

use anyhow::{bail, Result};

use crate::types::TblType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Client,
    Server,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypePair {
    pub client: Option<String>,
    pub server: Option<String>,
    pub canonical: String,
    /// 任一侧使用了 `T[]` / `T[][]` / `T[][][]`。
    pub array_used: bool,
}

/// 解析 `client::server`。非 `::` 的普通类型返回两侧都为空、canonical 为原值的结构。
pub fn parse(raw: &str) -> Result<TypePair> {
    let raw = raw.trim();
    let mut parts = raw.split("::");
    let first = parts.next().unwrap_or("").trim();
    let second = parts.next();
    if parts.next().is_some() {
        bail!("类型单元格最多只能有一个 `::`：{raw}");
    }
    let (client_raw, server_raw) = match second {
        Some(second) => (Some(first), Some(second.trim())),
        // `d` 下不写 `::`，右半部分为空：等价于 `str::`（仅客户端）。
        None => (Some(first), Some("")),
    };
    let client = client_raw.filter(|s| !s.is_empty()).map(str::to_string);
    let server = server_raw.filter(|s| !s.is_empty()).map(str::to_string);
    let array_used = client.as_deref().is_some_and(has_array_suffix)
        || server.as_deref().is_some_and(has_array_suffix);
    let client_norm = client.as_deref().and_then(normalize);
    let server_norm = server.as_deref().and_then(normalize);
    // 不做类型之间的硬编码兼容矩阵：两侧各自必须能解析成合法类型，
    // 是否真的兼容由“同一单元格分别按两侧类型校验”决定。
    for (label, ty) in [("客户端", &client), ("服务端", &server)] {
        if let Some(ty) = ty {
            let check = normalize(ty).unwrap_or_else(|| ty.clone());
            if TblType::parse(&check).is_none() {
                bail!("{label}类型无法识别：{ty}");
            }
        }
    }
    let canonical = client_norm
        .or(server_norm)
        .unwrap_or_else(|| "txt".to_string());
    if canonical != "txt" && TblType::parse(&canonical).is_none() {
        bail!("无法识别的类型：{canonical}");
    }
    Ok(TypePair { client, server, canonical, array_used })
}

fn has_array_suffix(s: &str) -> bool {
    s.trim_end().ends_with("[]")
}

/// `int[]` -> `List<int>`；`int[][]` -> `List<List<int>>`；`txt` -> 文本。
/// 非数组、非 txt 的类型原样返回并校验。
fn normalize(s: &str) -> Option<String> {
    let s = s.trim();
    if s == "txt" {
        return None;
    }
    let mut level = 0usize;
    let mut base = s;
    while let Some(stripped) = base.strip_suffix("[]") {
        level += 1;
        base = stripped.trim_end();
    }
    if level > 3 {
        return Some(format!("__invalid__:{s}"));
    }
    if level == 0 {
        return Some(s.to_string());
    }
    let mut ty = base.to_string();
    for _ in 0..level {
        ty = format!("List<{ty}>");
    }
    Some(ty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dual_and_canonical() {
        let p = parse("int::txt").unwrap();
        assert_eq!(p.client.as_deref(), Some("int"));
        assert_eq!(p.server.as_deref(), Some("txt"));
        assert_eq!(p.canonical, "int");

        let single = parse("int").unwrap();
        assert_eq!(single.client.as_deref(), Some("int"));
        assert_eq!(single.server, None);

        let empty = parse("::").unwrap();
        assert_eq!(empty.client, None);
        assert_eq!(empty.server, None);
        assert_eq!(empty.canonical, "txt");
        let blank = parse("").unwrap();
        assert_eq!(blank.client, None);
        assert_eq!(blank.server, None);

        let p = parse("::List<int>").unwrap();
        assert_eq!(p.client, None);
        assert_eq!(p.server.as_deref(), Some("List<int>"));
        assert_eq!(p.canonical, "List<int>");

        let p = parse("List<int>::Tuple2<int,int>").unwrap();
        assert_eq!(p.canonical, "List<int>");
        assert_eq!(p.client.as_deref(), Some("List<int>"));
        assert_eq!(p.server.as_deref(), Some("Tuple2<int,int>"));

        let p = parse("List<int>::int[]").unwrap();
        assert_eq!(p.canonical, "List<int>");
        assert!(p.array_used);
    }

    #[test]
    fn allows_any_syntactically_valid_pair() {
        // 兼容性交给两侧单元格校验，不在类型层硬编码。
        assert!(parse("int::long").is_ok());
        assert!(parse("@A::@B").is_ok());
        assert!(parse("List<int>::List<long>").is_ok());
        assert!(parse("int::List<int>").is_ok());
        assert!(parse("List<int>::Tuple2<int,int>").is_ok());
        assert!(parse("int::NoSuchType").is_err());
        assert!(parse("a::b::c").is_err());
    }
}
