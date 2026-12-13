#!/bin/bash
# tests/03_export/test_export_arrays.sh
#
# 原生数组 T[] / T[][] / T[][][] 与 Tuple5/6 必须贯通
# 解析 → 校验 → 7 个代码生成后端 → BIN 全量导出。
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
source "$SCRIPT_DIR/../helpers/common.sh"
begin_test "export/arrays-tuples"

setup_empty_workspace
cat > "$WORK_DIR/arr.tblschema" <<'EOF'
#!tblschema v1
# @meta id: arr
# @meta name: arrays

[g/T] table
id     | int                                  | cs | ID
nums   | int[]                                | cs | 1d
grid   | int[][]                              | cs | 2d
cube   | int[][][]                            | cs | 3d
names  | str[]                                | cs | str arr
heroes | @H[]                                 | cs | ref arr
five   | Tuple5<int,int,int,int,int>          | cs | t5
six    | Tuple6<int,int,int,int,int,int>      | cs | t6
fives  | List<Tuple5<int,int,int,int,int>>    | cs | t5 list
fivem  | Map<str,Tuple5<int,int,int,int,int>> | cs | t5 map
dates  | date[][][]                           | s  | date 3d
# @preset
1 | 1;2;3 | 1,2;3,4 | 1,2:3,4;5,6:7,8 | a;b | 1;2 | 1,2,3,4,5 | 1,2,3,4,5,6 | 1,2,3,4,5;6,7,8,9,10 | k:1,2,3,4,5 | 1704067200000,1717200000000:1735689600000,1,2,3

[g/H] table
id | int | cs | ID
name | str | cs | name
# @preset
1 | a
2 | b
EOF

run_cli project new --from-file "$WORK_DIR/arr.tblschema" --id arr
assert_exit 0
run_cli --project arr validate
assert_exit 0
assert_contains "验证通过"

run_cli --project arr export code --all -o out
assert_exit 0

OUT="$WORK_DIR/projects/arr/out"
# C#：原生数组声明 + BIN 精确读取。
assert_file_contains "$OUT/client/csharp_unity/TTpl.cs" "public int\[\] Nums = System.Array.Empty<int>()"
assert_file_contains "$OUT/client/csharp_unity/TTpl.cs" "public int\[\]\[\]\[\] Cube"
assert_file_contains "$OUT/client/csharp_unity/TTpl.cs" "t.GetArray2<int>"
assert_file_contains "$OUT/client/csharp_unity/TTpl.cs" "t.GetArray3<int>"
assert_file_contains "$OUT/client/csharp_unity/TTpl.cs" "GetTuple5<"
assert_file_contains "$OUT/client/csharp_unity/TTpl.cs" "GetListTuple5<"
assert_file_contains "$OUT/client/csharp_unity/Tbl.cs" "struct Tuple5<"
assert_file_contains "$OUT/client/csharp_unity/TblBin.cs" "public T\[\]\[\]\[\] GetArray3<T>"

# Java：基本类型数组（不是包装类 List）。
assert_file_contains "$OUT/server/java/com/game/config/tpl/TTpl.java" "private int\[\] nums"
assert_file_contains "$OUT/server/java/com/game/config/tpl/TTpl.java" "private int\[\]\[\] grid"
assert_file_contains "$OUT/server/java/com/game/config/tpl/TTpl.java" "Tuple5<Integer,Integer,Integer,Integer,Integer>"
assert_file_exists "$OUT/server/java/com/game/config/types/Tuple5.java"

# Go / C++ / TS / Lua / GDScript。
assert_file_contains "$OUT/server/go/config/t_tpl.go" "Nums \[\]int32"
assert_file_contains "$OUT/server/go/config/t_tpl.go" "ParseTuple5"
assert_file_contains "$OUT/server/cpp/TTpl.h" "std::vector<std::vector<int32_t>> grid"
assert_file_contains "$OUT/client/typescript/T.ts" "cube: number\[\]\[\]\[\]"
assert_file_contains "$OUT/client/typescript/T.ts" "five: \[number, number, number, number, number\]"
assert_file_contains "$OUT/client/lua/T.lua" "five={1, 2, 3, 4, 5}"
assert_file_contains "$OUT/client/gdscript/T.gd" "five = \[1, 2, 3, 4, 5\]"

# BIN：数组复用 List 编码，全量模式必须放行。
run_cli --project arr export data --bin --bin-side all -o bindata
assert_exit 0
assert_file_exists "$WORK_DIR/projects/arr/bindata/bin/config.bytes"

# 双端异构：List<int>::int[] 编码等价，--bin-side all 不再拒绝。
cat > "$WORK_DIR/dual.tblschema" <<'EOF'
#!tblschema v1
# @meta id: dualarr
# @meta name: dual arrays

[g/D] table
id | int              | cs | ID
v  | List<int>::int[] | d  | dual array
# @preset
1 | 1;2;3
EOF
run_cli project new --from-file "$WORK_DIR/dual.tblschema" --id dualarr
assert_exit 0
run_cli --project dualarr validate
assert_exit 0
run_cli --project dualarr export data --bin --bin-side all -o bindata
assert_exit 0
assert_file_exists "$WORK_DIR/projects/dualarr/bindata/bin/config.bytes"

# 数组 / 数组之间不同维度仍是异构，必须拒绝 all 模式。
cat > "$WORK_DIR/bad.tblschema" <<'EOF'
#!tblschema v1
# @meta id: badarr
# @meta name: bad arrays

[g/B] table
id | int         | cs | ID
v  | int[]::int[][] | d | bad
# @preset
1 | 1;2
EOF
run_cli project new --from-file "$WORK_DIR/bad.tblschema" --id badarr
assert_exit 0
run_cli --project badarr export data --bin --bin-side all -o bindata
assert_exit 1
assert_stderr_contains "编码不同"

cleanup
end_tests
