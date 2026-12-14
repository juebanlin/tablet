#!/bin/bash
# tests/03_export/test_export_data_csv.sh
#
# CSV 是与 JSON/XML 同级的通用数据格式：
# 每节点一个 <Node>.csv，默认全端，可选列过滤 / 类型行 / enum，另出 _sep.csv + _meta.csv。
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
source "$SCRIPT_DIR/../helpers/common.sh"
begin_test "export/data-csv"

setup_empty_workspace
cat > "$WORK_DIR/s.tblschema" <<'EOF'
#!tblschema v1
# @meta id: csvt
# @meta name: csv test

[g/E] enum
# @preset
1 | WARRIOR | 战士

[g/S] struct flat
a | int | a

[g/T] table
id     | int              | cs | ID
name   | str              | cs | 名字
c_only | int              | c  | 客户端
s_only | int              | s  | 服务端
v      | List<int>::int[] | d  | 双端
kind   | @E               | cs | 枚举引用
item   | @S               | cs | Struct 引用
# @preset
1 | a,b | 10 | 20 | 1;2;3 | 1 | 7

[g/C] constant
# @preset
max_level | int       | 100    | cs | 上限
gm_names  | List<str> | gm1;gm2 | s  | GM
EOF

run_cli project new --from-file "$WORK_DIR/s.tblschema" --id csvt
assert_exit 0

# 默认：全端、无类型行、table + constant + _seps
run_cli --project csvt export data --csv
assert_exit 0
CSV="$WORK_DIR/projects/csvt/gen/server/data/csv"
assert_file_exists "$CSV/T.csv"
assert_file_exists "$CSV/C.csv"
assert_file_exists "$CSV/_sep.csv"
[ ! -f "$CSV/_meta.csv" ] && _pass "默认不生成 _meta.csv" || _fail "默认不应生成 _meta.csv"
assert_file_contains "$CSV/T.csv" "id,name,c_only,s_only,v,kind,item"
assert_file_contains "$CSV/T.csv" '"a,b"'
assert_file_contains "$CSV/C.csv" "gm_names,List<str>,gm1;gm2"
assert_file_contains "$CSV/_sep.csv" "list,;"
[ ! -f "$CSV/E.csv" ] && _pass "默认不导出 enum" || _fail "默认不应导出 enum"

# 客户端过滤 + 类型行：服务端列消失，类型按侧取
run_cli --project csvt export data --csv --csv-side client --csv-types
assert_exit 0
CSV="$WORK_DIR/projects/csvt/gen/server/data/csv"
assert_file_contains "$CSV/T.csv" "id,name,c_only,v,kind,item"
assert_file_contains "$CSV/T.csv" "int,str,int,List<int>,@E,@S"
assert_file_not_contains "$CSV/T.csv" "s_only"
assert_file_contains "$CSV/C.csv" "max_level,int,100"
assert_file_not_contains "$CSV/C.csv" "gm_names"

# 服务端过滤：客户端列消失，双端取服务端类型
run_cli --project csvt export data --csv --csv-side server --csv-types
assert_exit 0
CSV="$WORK_DIR/projects/csvt/gen/server/data/csv"
assert_file_contains "$CSV/T.csv" "id,name,s_only,v,kind,item"
assert_file_contains "$CSV/T.csv" "int,str,int,int\[\],@E,@S"
assert_file_not_contains "$CSV/T.csv" "c_only"

# enum 只在 --csv-enums 时出现
run_cli --project csvt export data --csv --csv-enums
assert_exit 0
CSV="$WORK_DIR/projects/csvt/gen/server/data/csv"
assert_file_exists "$CSV/E.csv"
assert_file_contains "$CSV/E.csv" "1,WARRIOR,战士"

# --csv-meta 才生成节点类型表
run_cli --project csvt export data --csv --csv-meta
assert_exit 0
CSV="$WORK_DIR/projects/csvt/gen/server/data/csv"
assert_file_exists "$CSV/_meta.csv"
assert_file_contains "$CSV/_meta.csv" "T.csv,table"
assert_file_contains "$CSV/_meta.csv" "C.csv,constant"
assert_file_contains "$CSV/_meta.csv" "E.csv,enum"
assert_file_contains "$CSV/_meta.csv" "S.csv,struct"

# 不指定格式时 JSON + XML + CSV 全出（CSV 与 JSON/XML 平级）
rm -rf "$WORK_DIR/projects/csvt/gen/server/data/csv"
run_cli --project csvt export data
assert_exit 0
assert_file_exists "$WORK_DIR/projects/csvt/gen/server/data/json/T.json"
assert_file_exists "$WORK_DIR/projects/csvt/gen/server/data/xml/T.xml"
assert_file_exists "$WORK_DIR/projects/csvt/gen/server/data/csv/T.csv"
assert_file_exists "$WORK_DIR/projects/csvt/gen/server/data/csv/_sep.csv"

cleanup
end_tests
