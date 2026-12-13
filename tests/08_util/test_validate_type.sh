#!/bin/bash
# tests/08_util/test_validate_type.sh — util validate-type 测试
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
source "$SCRIPT_DIR/../helpers/common.sh"
begin_test "util/validate-type"

# ── 基本类型通过 ──
run_cli_raw util validate-type int 42
assert_exit 0

run_cli_raw util validate-type str "hello"
assert_exit 0

run_cli_raw util validate-type bool true
assert_exit 0

# ── List 类型通过 ──
run_cli_raw util validate-type "List<int>" "1;2;3"
assert_exit 0

# ── Map 类型通过 ──
run_cli_raw util validate-type "Map<str,int>" "name:10;age:20"
assert_exit 0

# ── 类型不匹配失败 ──
run_cli_raw util validate-type "List<int>" "1;abc;3"
assert_exit 1

run_cli_raw util validate-type int "not_a_number"
assert_exit 1

# ── 自定义分隔符 ──
run_cli_raw util validate-type "List<int>" "1|2|3" --sep List="|"
assert_exit 0

# ── 原生数组：表示与同层 List 一致 ──
run_cli_raw util validate-type "int[]" "1;2;3"
assert_exit 0
run_cli_raw util validate-type "int[][]" "1,2;3,4"
assert_exit 0
run_cli_raw util validate-type "int[][][]" "1,2:3,4;5,6:7,8"
assert_exit 0
run_cli_raw util validate-type "str[]" "a;b"
assert_exit 0
run_cli_raw util validate-type "@Hero[]" "1;2"
assert_exit 0

# 数组非法：四层 / txt 叶子 / 嵌套容器做叶子
run_cli_raw util validate-type "int[][][][]" "1"
assert_exit 1
run_cli_raw util validate-type "txt[]" "a"
assert_exit 1
run_cli_raw util validate-type "List<int>[]" "1"
assert_exit 1

# ── Tuple5 / Tuple6 ──
run_cli_raw util validate-type "Tuple5<int,int,int,int,int>" "1,2,3,4,5"
assert_exit 0
run_cli_raw util validate-type "Tuple6<int,int,int,int,int,int>" "1,2,3,4,5,6"
assert_exit 0
run_cli_raw util validate-type "Tuple5<int,int,int,int,int>" "1,2,3"
assert_exit 1

end_tests
