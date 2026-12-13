package {{PACKAGE}};

import java.util.*;
import java.util.regex.Pattern;

@SuppressWarnings("unchecked")
public enum Paradigm {
    INT, LONG, FLOAT, DOUBLE, BOOL, STR,
    LIST, SET, MAP,
    ARRAY, ARRAY2, ARRAY3,
    TUPLE2, TUPLE3, TUPLE4, TUPLE5, TUPLE6,
    LIST_TUPLE2, LIST_TUPLE3, LIST_TUPLE4, LIST_TUPLE5, LIST_TUPLE6,
    MAP_TUPLE2, MAP_TUPLE3, MAP_TUPLE4, MAP_TUPLE5, MAP_TUPLE6, MAP_LIST,
    LIST_LIST,
    LIST_LIST_LIST,
    LIST_MAP,
    MAP_MAP,
    ;

    /**
     * 按类型的**结构**判定（根类型 + 泛型参数），不做文本模板通配匹配。
     *
     * 旧实现用 "List<?>" 这类模板逐条匹配，? 会吞掉任意字符串：
     * List<Tuple2<str,str>> 同时命中 LIST 和 LIST_TUPLE2，先声明的 LIST 胜出，
     * 解析结果退化成 List<String>，业务侧转 Tuple2 时 ClassCastException。
     * 结构化判定没有歧义，也不需要靠枚举顺序。
     */
    public static Paradigm of(String tblType) {
        try {
            return ofNode(TypeNode.parse(tblType));
        } catch (RuntimeException e) {
            return STR; // 畸形类型不在这里抛：导出侧已校验，运行时按字符串兜底
        }
    }

    private static Paradigm ofNode(TypeNode t) {
        switch (t.name) {
            case "int": return INT;
            case "long": case "date": return LONG;
            case "float": return FLOAT;
            case "double": return DOUBLE;
            case "bool": return BOOL;
            case "str": case "txt": return STR;
            case "Set": return SET;
            case "Array": return ARRAY;
            case "Array2": return ARRAY2;
            case "Array3": return ARRAY3;
            case "List":
                if (t.args.size() == 1) {
                    String inner = t.args.get(0).name;
                    if ("Tuple2".equals(inner)) return LIST_TUPLE2;
                    if ("Tuple3".equals(inner)) return LIST_TUPLE3;
                    if ("Tuple4".equals(inner)) return LIST_TUPLE4;
                    if ("Tuple5".equals(inner)) return LIST_TUPLE5;
                    if ("Tuple6".equals(inner)) return LIST_TUPLE6;
                    if ("List".equals(inner)) {
                        TypeNode innerList = t.args.get(0);
                        if (innerList.args.size() == 1 && "List".equals(innerList.args.get(0).name)) return LIST_LIST_LIST;
                        return LIST_LIST;
                    }
                    if ("Map".equals(inner) && t.args.get(0).args.size() == 2) return LIST_MAP;
                }
                return LIST;
            case "Map":
                if (t.args.size() == 2) {
                    String val = t.args.get(1).name;
                    if ("Tuple2".equals(val)) return MAP_TUPLE2;
                    if ("Tuple3".equals(val)) return MAP_TUPLE3;
                    if ("Tuple4".equals(val)) return MAP_TUPLE4;
                    if ("Tuple5".equals(val)) return MAP_TUPLE5;
                    if ("Tuple6".equals(val)) return MAP_TUPLE6;
                    if ("List".equals(val)) return MAP_LIST;
                    if ("Map".equals(val) && t.args.get(1).args.size() == 2) return MAP_MAP;
                }
                return MAP;
            case "Tuple2": return TUPLE2;
            case "Tuple3": return TUPLE3;
            case "Tuple4": return TUPLE4;
            case "Tuple5": return TUPLE5;
            case "Tuple6": return TUPLE6;
            default: return STR;
        }
    }

    /** 类型字符串的结构化表示：根名 + 泛型参数（基础类型没有参数）。 */
    private static final class TypeNode {
        final String name;
        final List<TypeNode> args;

        TypeNode(String name, List<TypeNode> args) {
            this.name = name;
            this.args = args;
        }

        static TypeNode parse(String type) {
            String t = type == null ? "" : type.trim();
            // 原生数组后缀：int[] / int[][] / int[][][]。转成 Array* 节点，
            // 叶子仍走同一套结构解析，`collectLeaves` 能正确取到 int / @X。
            int dims = 0;
            while (t.endsWith("[]")) {
                dims++;
                t = t.substring(0, t.length() - 2).trim();
            }
            if (dims > 0) {
                String name = dims == 1 ? "Array" : dims == 2 ? "Array2" : "Array3";
                List<TypeNode> args = new ArrayList<>();
                args.add(parse(t));
                return new TypeNode(name, args);
            }
            int lt = t.indexOf('<');
            if (lt < 0) return new TypeNode(t, new ArrayList<TypeNode>());
            int rt = t.lastIndexOf('>');
            if (rt < lt) throw new IllegalArgumentException("非法类型: " + type);
            String name = t.substring(0, lt).trim();
            List<TypeNode> args = new ArrayList<>();
            for (String part : splitTopLevel(t.substring(lt + 1, rt), ',')) {
                String p = part.trim();
                if (!p.isEmpty()) args.add(parse(p));
            }
            return new TypeNode(name, args);
        }
    }

    /** 按顶层分隔符切分，忽略 <> 内部的分隔符。 */
    private static List<String> splitTopLevel(String s, char delimiter) {
        List<String> parts = new ArrayList<>();
        int depth = 0;
        int start = 0;
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == '<') depth++;
            else if (c == '>') depth--;
            else if (c == delimiter && depth == 0) {
                parts.add(s.substring(start, i));
                start = i + 1;
            }
        }
        parts.add(s.substring(start));
        return parts;
    }

    /** 空单元格的默认值；数组需要 tblType 里的叶子类型才能生成精确的原始数组。 */
    public Object defaultValue(String tblType) {
        switch (this) {
            case INT: return 0;
            case LONG: return 0L;
            case FLOAT: return 0f;
            case DOUBLE: return 0.0;
            case BOOL: return false;
            case STR: return "";
            case LIST: case LIST_TUPLE2: case LIST_TUPLE3: case LIST_TUPLE4:
            case LIST_TUPLE5: case LIST_TUPLE6:
            case LIST_LIST: case LIST_LIST_LIST: case LIST_MAP:
                return new ArrayList<>();
            case SET: return new HashSet<>();
            case MAP: case MAP_TUPLE2: case MAP_TUPLE3: case MAP_TUPLE4:
            case MAP_TUPLE5: case MAP_TUPLE6: case MAP_LIST:
            case MAP_MAP:
                return new LinkedHashMap<>();
            case TUPLE2: return new {{PACKAGE}}.types.Tuple2<>(0, 0);
            case TUPLE3: return new {{PACKAGE}}.types.Tuple3<>(0, 0, 0);
            case TUPLE4: return new {{PACKAGE}}.types.Tuple4<>(0, 0, 0, 0);
            case TUPLE5: return new {{PACKAGE}}.types.Tuple5<>(0, 0, 0, 0, 0);
            case TUPLE6: return new {{PACKAGE}}.types.Tuple6<>(0, 0, 0, 0, 0, 0);
            case ARRAY: return zeroArray(tblType, 1);
            case ARRAY2: return zeroArray(tblType, 2);
            case ARRAY3: return zeroArray(tblType, 3);
            default: return null;
        }
    }

    private static String leafType(String tblType) {
        String[] leaves = extractInnerTypes(tblType);
        return leaves.length > 0 ? leaves[0] : "str";
    }

    /** 叶子对应的 Java 原始类型名（ref 叶子在数据层就是 int）。 */
    private static String leafKind(String leaf) {
        if (leaf != null && leaf.startsWith("@")) return "int";
        switch (leaf == null ? "" : leaf) {
            case "int": return "int";
            case "long": case "date": return "long";
            case "float": return "float";
            case "double": return "double";
            case "bool": return "boolean";
            default: return "str";
        }
    }

    private static Object zeroArray(String tblType, int dims) {
        String kind = leafKind(leafType(tblType));
        switch (kind) {
            case "int":
                return dims == 1 ? new int[0] : dims == 2 ? new int[0][] : new int[0][][];
            case "long":
                return dims == 1 ? new long[0] : dims == 2 ? new long[0][] : new long[0][][];
            case "float":
                return dims == 1 ? new float[0] : dims == 2 ? new float[0][] : new float[0][][];
            case "double":
                return dims == 1 ? new double[0] : dims == 2 ? new double[0][] : new double[0][][];
            case "boolean":
                return dims == 1 ? new boolean[0] : dims == 2 ? new boolean[0][] : new boolean[0][][];
            default:
                return dims == 1 ? new String[0] : dims == 2 ? new String[0][] : new String[0][][];
        }
    }

    public Object parse(String raw, String tblType, SepConfig sep) {
        String[] innerTypes = extractInnerTypes(tblType);
        switch (this) {
            case INT: return Integer.parseInt(raw);
            case LONG: return Long.parseLong(raw);
            case FLOAT: return Float.parseFloat(raw);
            case DOUBLE: return Double.parseDouble(raw);
            case BOOL: return "true".equals(raw) || "1".equals(raw);
            case STR: return raw;
            case LIST: return splitPrimitives(raw, sep.list, innerTypes[0]);
            case ARRAY: return parsePrimitiveArray(raw, innerTypes[0], sep.list);
            case ARRAY2: return parsePrimitiveArray2(raw, innerTypes[0], sep.listListList, sep.listListItem);
            case ARRAY3: return parsePrimitiveArray3(raw, innerTypes[0], sep.listListListOuter, sep.listListListMiddle, sep.listListListItem);
            case SET: return new HashSet<>(splitPrimitives(raw, sep.set, innerTypes[0]));
            case MAP: return parseMap(raw, innerTypes, sep.mapKv, sep.mapEntry);
            case TUPLE2: return parseTuple(raw, innerTypes, sep.tuple2, 2);
            case TUPLE3: return parseTuple(raw, innerTypes, sep.tuple3, 3);
            case TUPLE4: return parseTuple(raw, innerTypes, sep.tuple4, 4);
            case TUPLE5: return parseTuple(raw, innerTypes, sep.tuple5, 5);
            case TUPLE6: return parseTuple(raw, innerTypes, sep.tuple6, 6);
            case LIST_TUPLE2: return parseListTuple(raw, innerTypes, sep.listTuple2Tuple, sep.listTuple2List, 2);
            case LIST_TUPLE3: return parseListTuple(raw, innerTypes, sep.listTuple3Tuple, sep.listTuple3List, 3);
            case LIST_TUPLE4: return parseListTuple(raw, innerTypes, sep.listTuple4Tuple, sep.listTuple4List, 4);
            case LIST_TUPLE5: return parseListTuple(raw, innerTypes, sep.listTuple5Tuple, sep.listTuple5List, 5);
            case LIST_TUPLE6: return parseListTuple(raw, innerTypes, sep.listTuple6Tuple, sep.listTuple6List, 6);
            case MAP_TUPLE2: return parseMapTuple(raw, innerTypes, sep.mapTuple2Kv, sep.mapTuple2Tuple, sep.mapTuple2Entry, 2);
            case MAP_TUPLE3: return parseMapTuple(raw, innerTypes, sep.mapTuple3Kv, sep.mapTuple3Tuple, sep.mapTuple3Entry, 3);
            case MAP_TUPLE4: return parseMapTuple(raw, innerTypes, sep.mapTuple4Kv, sep.mapTuple4Tuple, sep.mapTuple4Entry, 4);
            case MAP_TUPLE5: return parseMapTuple(raw, innerTypes, sep.mapTuple5Kv, sep.mapTuple5Tuple, sep.mapTuple5Entry, 5);
            case MAP_TUPLE6: return parseMapTuple(raw, innerTypes, sep.mapTuple6Kv, sep.mapTuple6Tuple, sep.mapTuple6Entry, 6);
            case MAP_LIST: return parseMapList(raw, innerTypes, sep.mapListKv, sep.mapListItem, sep.mapListEntry);
            case LIST_LIST: return parseListList(raw, innerTypes, sep.listListList, sep.listListItem);
            case LIST_LIST_LIST: return parseListListList(raw, innerTypes, sep.listListListOuter, sep.listListListMiddle, sep.listListListItem);
            case LIST_MAP: return parseListMap(raw, innerTypes, sep.listMapList, sep.listMapEntry, sep.listMapKv);
            case MAP_MAP: return parseMapMap(raw, innerTypes, sep.mapMapKv, sep.mapMapEntry, sep.mapMapInnerKv, sep.mapMapInnerEntry);
            default: return raw;
        }
    }

    /**
     * 取出类型里所有**叶子类型**（按出现顺序）。
     *
     * 和 {@link #of} 共用同一份结构解析：List<Tuple2<str,str>> 的叶子是
     * ["str","str"]，不是按逗号硬切出来的 ["Tuple2<str","str>"]。
     */
    private static String[] extractInnerTypes(String tblType) {
        List<String> out = new ArrayList<>();
        try {
            collectLeaves(TypeNode.parse(tblType), out);
        } catch (RuntimeException ignored) {
            // 畸形类型：交给 parse() 的默认分支按字符串处理
        }
        return out.toArray(new String[0]);
    }

    private static void collectLeaves(TypeNode t, List<String> out) {
        if (t.args.isEmpty()) {
            out.add(t.name);
            return;
        }
        for (TypeNode arg : t.args) collectLeaves(arg, out);
    }

    private static List<Object> splitPrimitives(String raw, String sep, String elemType) {
        List<Object> list = new ArrayList<>();
        for (String s : raw.split(Pattern.quote(sep))) {
            String t = s.trim();
            if (!t.isEmpty()) list.add(parsePrimitive(t, elemType));
        }
        return list;
    }

    private static Map<Object, Object> parseMap(String raw, String[] types, String kvSep, String entrySep) {
        Map<Object, Object> map = new LinkedHashMap<>();
        for (String entry : raw.split(Pattern.quote(entrySep))) {
            String e = entry.trim();
            if (e.isEmpty()) continue;
            int idx = e.indexOf(kvSep);
            if (idx > 0) {
                map.put(parsePrimitive(e.substring(0, idx).trim(), types[0]),
                        parsePrimitive(e.substring(idx + kvSep.length()).trim(), types[1]));
            }
        }
        return map;
    }

    private static Object parseTuple(String raw, String[] types, String sep, int size) {
        String[] parts = raw.split(Pattern.quote(sep), size);
        Object[] vals = new Object[size];
        for (int i = 0; i < size; i++) {
            vals[i] = i < parts.length ? parsePrimitive(parts[i].trim(), types[i]) : 0;
        }
        switch (size) {
            case 2: return new {{PACKAGE}}.types.Tuple2<>(vals[0], vals[1]);
            case 3: return new {{PACKAGE}}.types.Tuple3<>(vals[0], vals[1], vals[2]);
            case 4: return new {{PACKAGE}}.types.Tuple4<>(vals[0], vals[1], vals[2], vals[3]);
            case 5: return new {{PACKAGE}}.types.Tuple5<>(vals[0], vals[1], vals[2], vals[3], vals[4]);
            default: return new {{PACKAGE}}.types.Tuple6<>(vals[0], vals[1], vals[2], vals[3], vals[4], vals[5]);
        }
    }

    /** 切出非空片段；原生数组按长度精确分配。 */
    private static String[] splitRaw(String raw, String sep) {
        if (raw == null || raw.isEmpty()) return new String[0];
        List<String> out = new ArrayList<>();
        for (String p : raw.split(Pattern.quote(sep))) {
            String t = p.trim();
            if (!t.isEmpty()) out.add(t);
        }
        return out.toArray(new String[0]);
    }

    private static Object parsePrimitiveArray(String raw, String leaf, String sep) {
        String[] parts = splitRaw(raw, sep);
        switch (leafKind(leaf)) {
            case "int": {
                int[] a = new int[parts.length];
                for (int i = 0; i < parts.length; i++) a[i] = Integer.parseInt(parts[i]);
                return a;
            }
            case "long": {
                long[] a = new long[parts.length];
                for (int i = 0; i < parts.length; i++) a[i] = Long.parseLong(parts[i]);
                return a;
            }
            case "float": {
                float[] a = new float[parts.length];
                for (int i = 0; i < parts.length; i++) a[i] = Float.parseFloat(parts[i]);
                return a;
            }
            case "double": {
                double[] a = new double[parts.length];
                for (int i = 0; i < parts.length; i++) a[i] = Double.parseDouble(parts[i]);
                return a;
            }
            case "boolean": {
                boolean[] a = new boolean[parts.length];
                for (int i = 0; i < parts.length; i++) a[i] = "true".equals(parts[i]) || "1".equals(parts[i]);
                return a;
            }
            default:
                return parts;
        }
    }

    private static Object parsePrimitiveArray2(String raw, String leaf, String outerSep, String innerSep) {
        String[] rows = splitRaw(raw, outerSep);
        String[][] cells = new String[rows.length][];
        for (int i = 0; i < rows.length; i++) cells[i] = splitRaw(rows[i], innerSep);
        switch (leafKind(leaf)) {
            case "int": {
                int[][] a = new int[cells.length][];
                for (int i = 0; i < cells.length; i++) {
                    a[i] = new int[cells[i].length];
                    for (int j = 0; j < cells[i].length; j++) a[i][j] = Integer.parseInt(cells[i][j]);
                }
                return a;
            }
            case "long": {
                long[][] a = new long[cells.length][];
                for (int i = 0; i < cells.length; i++) {
                    a[i] = new long[cells[i].length];
                    for (int j = 0; j < cells[i].length; j++) a[i][j] = Long.parseLong(cells[i][j]);
                }
                return a;
            }
            case "float": {
                float[][] a = new float[cells.length][];
                for (int i = 0; i < cells.length; i++) {
                    a[i] = new float[cells[i].length];
                    for (int j = 0; j < cells[i].length; j++) a[i][j] = Float.parseFloat(cells[i][j]);
                }
                return a;
            }
            case "double": {
                double[][] a = new double[cells.length][];
                for (int i = 0; i < cells.length; i++) {
                    a[i] = new double[cells[i].length];
                    for (int j = 0; j < cells[i].length; j++) a[i][j] = Double.parseDouble(cells[i][j]);
                }
                return a;
            }
            case "boolean": {
                boolean[][] a = new boolean[cells.length][];
                for (int i = 0; i < cells.length; i++) {
                    a[i] = new boolean[cells[i].length];
                    for (int j = 0; j < cells[i].length; j++) a[i][j] = "true".equals(cells[i][j]) || "1".equals(cells[i][j]);
                }
                return a;
            }
            default:
                return cells;
        }
    }

    private static Object parsePrimitiveArray3(String raw, String leaf, String outerSep, String middleSep, String innerSep) {
        String[] blocks = splitRaw(raw, outerSep);
        String[][][] cells = new String[blocks.length][][];
        for (int i = 0; i < blocks.length; i++) {
            String[] rows = splitRaw(blocks[i], middleSep);
            cells[i] = new String[rows.length][];
            for (int j = 0; j < rows.length; j++) cells[i][j] = splitRaw(rows[j], innerSep);
        }
        switch (leafKind(leaf)) {
            case "int": {
                int[][][] a = new int[cells.length][][];
                for (int i = 0; i < cells.length; i++) {
                    a[i] = new int[cells[i].length][];
                    for (int j = 0; j < cells[i].length; j++) {
                        a[i][j] = new int[cells[i][j].length];
                        for (int k = 0; k < cells[i][j].length; k++) a[i][j][k] = Integer.parseInt(cells[i][j][k]);
                    }
                }
                return a;
            }
            case "long": {
                long[][][] a = new long[cells.length][][];
                for (int i = 0; i < cells.length; i++) {
                    a[i] = new long[cells[i].length][];
                    for (int j = 0; j < cells[i].length; j++) {
                        a[i][j] = new long[cells[i][j].length];
                        for (int k = 0; k < cells[i][j].length; k++) a[i][j][k] = Long.parseLong(cells[i][j][k]);
                    }
                }
                return a;
            }
            case "float": {
                float[][][] a = new float[cells.length][][];
                for (int i = 0; i < cells.length; i++) {
                    a[i] = new float[cells[i].length][];
                    for (int j = 0; j < cells[i].length; j++) {
                        a[i][j] = new float[cells[i][j].length];
                        for (int k = 0; k < cells[i][j].length; k++) a[i][j][k] = Float.parseFloat(cells[i][j][k]);
                    }
                }
                return a;
            }
            case "double": {
                double[][][] a = new double[cells.length][][];
                for (int i = 0; i < cells.length; i++) {
                    a[i] = new double[cells[i].length][];
                    for (int j = 0; j < cells[i].length; j++) {
                        a[i][j] = new double[cells[i][j].length];
                        for (int k = 0; k < cells[i][j].length; k++) a[i][j][k] = Double.parseDouble(cells[i][j][k]);
                    }
                }
                return a;
            }
            case "boolean": {
                boolean[][][] a = new boolean[cells.length][][];
                for (int i = 0; i < cells.length; i++) {
                    a[i] = new boolean[cells[i].length][];
                    for (int j = 0; j < cells[i].length; j++) {
                        a[i][j] = new boolean[cells[i][j].length];
                        for (int k = 0; k < cells[i][j].length; k++)
                            a[i][j][k] = "true".equals(cells[i][j][k]) || "1".equals(cells[i][j][k]);
                    }
                }
                return a;
            }
            default:
                return cells;
        }
    }

    private static List<Object> parseListTuple(String raw, String[] types, String tupleSep, String listSep, int tupleSize) {
        List<Object> list = new ArrayList<>();
        for (String item : raw.split(Pattern.quote(listSep))) {
            String t = item.trim();
            if (!t.isEmpty()) list.add(parseTuple(t, types, tupleSep, tupleSize));
        }
        return list;
    }

    private static Map<Object, Object> parseMapTuple(String raw, String[] types, String kvSep, String tupleSep, String entrySep, int tupleSize) {
        Map<Object, Object> map = new LinkedHashMap<>();
        String[] valTypes = Arrays.copyOfRange(types, 1, types.length);
        for (String entry : raw.split(Pattern.quote(entrySep))) {
            String e = entry.trim();
            if (e.isEmpty()) continue;
            int idx = e.indexOf(kvSep);
            if (idx > 0) {
                Object key = parsePrimitive(e.substring(0, idx).trim(), types[0]);
                Object val = parseTuple(e.substring(idx + kvSep.length()).trim(), valTypes, tupleSep, tupleSize);
                map.put(key, val);
            }
        }
        return map;
    }

    /** List<List<T>>：外层 listListList，内层 listListItem；types 里是叶子类型。 */
    private static List<Object> parseListList(String raw, String[] types, String outerSep, String innerSep) {
        List<Object> outer = new ArrayList<>();
        if (raw == null || raw.isEmpty()) return outer;
        String leaf = types.length > 0 ? types[0] : "str";
        for (String row : raw.split(Pattern.quote(outerSep))) {
            String r = row.trim();
            if (r.isEmpty()) continue;
            outer.add(splitPrimitives(r, innerSep, leaf));
        }
        return outer;
    }

    /** List<List<List<T>>>：外层 listListListOuter，中层 listListListMiddle，内层 listListListItem。 */
    private static List<Object> parseListListList(String raw, String[] types, String outerSep, String middleSep, String innerSep) {
        List<Object> out = new ArrayList<>();
        if (raw == null || raw.isEmpty()) return out;
        String leaf = types.length > 0 ? types[0] : "str";
        for (String block : raw.split(Pattern.quote(outerSep))) {
            String b = block.trim();
            if (b.isEmpty()) continue;
            List<Object> rows = new ArrayList<>();
            for (String row : b.split(Pattern.quote(middleSep))) {
                String r = row.trim();
                if (r.isEmpty()) continue;
                rows.add(splitPrimitives(r, innerSep, leaf));
            }
            out.add(rows);
        }
        return out;
    }

    /** List<Map<K,V>>：外层 listMapList，条目 listMapEntry，kv listMapKv。 */
    private static List<Object> parseListMap(String raw, String[] types, String listSep, String entrySep, String kvSep) {
        List<Object> out = new ArrayList<>();
        if (raw == null || raw.isEmpty()) return out;
        for (String item : raw.split(Pattern.quote(listSep))) {
            String t = item.trim();
            if (!t.isEmpty()) out.add(parseMap(t, types, kvSep, entrySep));
        }
        return out;
    }

    /** Map<K,Map<K2,V>>：外层 mapMapKv/Entry，内层 mapMapInnerKv/Entry。 */
    private static Map<Object, Object> parseMapMap(String raw, String[] types, String kvSep, String entrySep,
                                                   String innerKvSep, String innerEntrySep) {
        Map<Object, Object> out = new LinkedHashMap<>();
        if (raw == null || raw.isEmpty()) return out;
        String[] innerTypes = types.length >= 3 ? new String[]{types[1], types[2]} : new String[]{"str", "str"};
        for (String entry : raw.split(Pattern.quote(entrySep))) {
            String e = entry.trim();
            if (e.isEmpty()) continue;
            int idx = e.indexOf(kvSep);
            if (idx > 0) {
                Object key = parsePrimitive(e.substring(0, idx).trim(), types[0]);
                Object val = parseMap(e.substring(idx + kvSep.length()).trim(), innerTypes, innerKvSep, innerEntrySep);
                out.put(key, val);
            }
        }
        return out;
    }

    private static Map<Object, Object> parseMapList(String raw, String[] types, String kvSep, String itemSep, String entrySep) {
        Map<Object, Object> map = new LinkedHashMap<>();
        for (String entry : raw.split(Pattern.quote(entrySep))) {
            String e = entry.trim();
            if (e.isEmpty()) continue;
            int idx = e.indexOf(kvSep);
            if (idx > 0) {
                Object key = parsePrimitive(e.substring(0, idx).trim(), types[0]);
                List<Object> val = splitPrimitives(e.substring(idx + kvSep.length()).trim(), itemSep, types[1]);
                map.put(key, val);
            }
        }
        return map;
    }

    private static Object parsePrimitive(String raw, String type) {
        if (raw == null || raw.isEmpty()) return 0;
        String t = type.trim();
        // 引用类型 @Xxx：元素始终是 int id（@S24 嵌套 ref 退化为 int）
        if (t.startsWith("@")) return Integer.parseInt(raw);
        switch (t) {
            case "int": return Integer.parseInt(raw);
            case "long": case "date": return Long.parseLong(raw);
            case "float": return Float.parseFloat(raw);
            case "double": return Double.parseDouble(raw);
            case "bool": return "true".equals(raw) || "1".equals(raw);
            default: return raw;
        }
    }
}