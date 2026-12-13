//! 双端异构类型（`export: d`）的类型单元格解析。
//!
//! 语法：`client::server`；空侧表示该侧不导出。两侧类型都必须是
//! `TblType::parse` 能识别的合法类型（含原生数组 `T[]` / `T[][]` / `T[][][]`）。
//! `txt` 可以作为任意一侧：它在规则层是“接受任意文本”的通配，因此不作为 canonical。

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
    // 不做类型之间的硬编码兼容矩阵：两侧各自必须能解析成合法类型，
    // 是否真的兼容由“同一单元格分别按两侧类型校验”决定。
    for (label, ty) in [("客户端", &client), ("服务端", &server)] {
        if let Some(ty) = ty {
            if TblType::parse(ty).is_none() {
                bail!("{label}类型无法识别：{ty}");
            }
        }
    }
    // canonical 用于 `.tbl` 数据解码、规则、JSON/XML 默认输出：
    // `txt` 是“任意文本”的通配，不能当结构类型用，跳过它取另一侧。
    let canonical = client
        .as_deref()
        .filter(|s| *s != "txt")
        .or_else(|| server.as_deref().filter(|s| *s != "txt"))
        .unwrap_or("txt")
        .to_string();
    Ok(TypePair { client, server, canonical })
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
    }

    #[test]
    fn arrays_are_first_class_types() {
        let p = parse("int[]::List<int>").unwrap();
        assert_eq!(p.canonical, "int[]");
        assert_eq!(p.client.as_deref(), Some("int[]"));

        let p = parse("List<int>::int[]").unwrap();
        assert_eq!(p.canonical, "List<int>");
        assert_eq!(p.server.as_deref(), Some("int[]"));

        let p = parse("::int[][]").unwrap();
        assert_eq!(p.canonical, "int[][]");
        assert_eq!(p.server.as_deref(), Some("int[][]"));

        let p = parse("int[][][]::@Hero[]").unwrap();
        assert_eq!(p.canonical, "int[][][]");
        assert_eq!(p.server.as_deref(), Some("@Hero[]"));

        assert!(parse("int[][][][]::txt").is_err());
        assert!(parse("List<int>[]::int[]").is_err());
    }

    #[test]
    fn allows_any_syntactically_valid_pair() {
        // 兼容性交给两侧单元格校验，不在类型层硬编码。
        assert!(parse("int::long").is_ok());
        assert!(parse("@A::@B").is_ok());
        assert!(parse("List<int>::List<long>").is_ok());
        assert!(parse("int::List<int>").is_ok());
        assert!(parse("List<int>::Tuple2<int,int>").is_ok());
        assert!(parse("Tuple5<int,int,int,int,int>::Tuple6<int,int,int,int,int,int>").is_ok());
        assert!(parse("int::NoSuchType").is_err());
        assert!(parse("a::b::c").is_err());
    }
}
