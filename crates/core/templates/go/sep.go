package {{PACKAGE}}

// SepConfig 包含项目所有分隔符配置，跟随每个数据文件加载。
// 字段命名为 snake_case 与数据文件保持一致。
type SepConfig struct {
	List string
	Set  string
	StructField     string
	ListStructList  string
	ListStructField string

	Tuple2 string
	Tuple3 string
	Tuple4 string
	Tuple5 string
	Tuple6 string

	MapKv    string
	MapEntry string

	ListTuple2Tuple string
	ListTuple2List  string
	ListTuple3Tuple string
	ListTuple3List  string
	ListTuple4Tuple string
	ListTuple4List  string
	ListTuple5Tuple string
	ListTuple5List  string
	ListTuple6Tuple string
	ListTuple6List  string

	MapTuple2Kv    string
	MapTuple2Tuple string
	MapTuple2Entry string
	MapTuple3Kv    string
	MapTuple3Tuple string
	MapTuple3Entry string
	MapTuple4Kv    string
	MapTuple4Tuple string
	MapTuple4Entry string
	MapTuple5Kv    string
	MapTuple5Tuple string
	MapTuple5Entry string
	MapTuple6Kv    string
	MapTuple6Tuple string
	MapTuple6Entry string

	MapListKv    string
	MapListItem  string
	MapListEntry string

	ListListList       string
	ListListItem       string
	ListListListOuter  string
	ListListListMiddle string
	ListListListItem   string

	ListMapList  string
	ListMapEntry string
	ListMapKv    string

	MapMapKv         string
	MapMapEntry      string
	MapMapInnerKv    string
	MapMapInnerEntry string
}

// 缺失字段时回退到默认分隔符（与 Rust SeparatorsSection::default() 一致）
func (s *SepConfig) fillDefaults() {
	defaultStr(&s.List, ";")
	defaultStr(&s.Set, ";")
	defaultStr(&s.StructField, ",")
	defaultStr(&s.ListStructList, ";")
	defaultStr(&s.ListStructField, ",")
	defaultStr(&s.Tuple2, ",")
	defaultStr(&s.Tuple3, ",")
	defaultStr(&s.Tuple4, ",")
	defaultStr(&s.Tuple5, ",")
	defaultStr(&s.Tuple6, ",")
	defaultStr(&s.MapKv, ":")
	defaultStr(&s.MapEntry, ";")
	defaultStr(&s.ListTuple2Tuple, ",")
	defaultStr(&s.ListTuple2List, ";")
	defaultStr(&s.ListTuple3Tuple, ",")
	defaultStr(&s.ListTuple3List, ";")
	defaultStr(&s.ListTuple4Tuple, ",")
	defaultStr(&s.ListTuple4List, ";")
	defaultStr(&s.ListTuple5Tuple, ",")
	defaultStr(&s.ListTuple5List, ";")
	defaultStr(&s.ListTuple6Tuple, ",")
	defaultStr(&s.ListTuple6List, ";")
	defaultStr(&s.MapTuple2Kv, ":")
	defaultStr(&s.MapTuple2Tuple, ",")
	defaultStr(&s.MapTuple2Entry, ";")
	defaultStr(&s.MapTuple3Kv, ":")
	defaultStr(&s.MapTuple3Tuple, ",")
	defaultStr(&s.MapTuple3Entry, ";")
	defaultStr(&s.MapTuple4Kv, ":")
	defaultStr(&s.MapTuple4Tuple, ",")
	defaultStr(&s.MapTuple4Entry, ";")
	defaultStr(&s.MapTuple5Kv, ":")
	defaultStr(&s.MapTuple5Tuple, ",")
	defaultStr(&s.MapTuple5Entry, ";")
	defaultStr(&s.MapTuple6Kv, ":")
	defaultStr(&s.MapTuple6Tuple, ",")
	defaultStr(&s.MapTuple6Entry, ";")
	defaultStr(&s.MapListKv, ":")
	defaultStr(&s.MapListItem, ",")
	defaultStr(&s.MapListEntry, ";")
	defaultStr(&s.ListListList, ";")
	defaultStr(&s.ListListItem, ",")
	defaultStr(&s.ListListListOuter, ";")
	defaultStr(&s.ListListListMiddle, ":")
	defaultStr(&s.ListListListItem, ",")
	defaultStr(&s.ListMapList, ";")
	defaultStr(&s.ListMapEntry, ",")
	defaultStr(&s.ListMapKv, ":")
	defaultStr(&s.MapMapKv, ":")
	defaultStr(&s.MapMapEntry, ";")
	defaultStr(&s.MapMapInnerKv, "=")
	defaultStr(&s.MapMapInnerEntry, ",")
}

func defaultStr(target *string, fallback string) {
	if *target == "" {
		*target = fallback
	}
}

// 从 JSON 数据文件中的 _sep 对象构建 SepConfig
func sepFromJSONMap(m map[string]string) SepConfig {
	cfg := SepConfig{
		List:            m["list"],
		Set:             m["set"],
		StructField:     m["struct_field"],
		ListStructList:  m["list_struct_list"],
		ListStructField: m["list_struct_field"],
		Tuple2:          m["tuple2"],
		Tuple3:          m["tuple3"],
		Tuple4:          m["tuple4"],
		Tuple5:          m["tuple5"],
		Tuple6:          m["tuple6"],
		MapKv:           m["map_kv"],
		MapEntry:        m["map_entry"],
		ListTuple2Tuple: m["list_tuple2_tuple"],
		ListTuple2List:  m["list_tuple2_list"],
		ListTuple3Tuple: m["list_tuple3_tuple"],
		ListTuple3List:  m["list_tuple3_list"],
		ListTuple4Tuple: m["list_tuple4_tuple"],
		ListTuple4List:  m["list_tuple4_list"],
		ListTuple5Tuple: m["list_tuple5_tuple"],
		ListTuple5List:  m["list_tuple5_list"],
		ListTuple6Tuple: m["list_tuple6_tuple"],
		ListTuple6List:  m["list_tuple6_list"],
		MapTuple2Kv:     m["map_tuple2_kv"],
		MapTuple2Tuple:  m["map_tuple2_tuple"],
		MapTuple2Entry:  m["map_tuple2_entry"],
		MapTuple3Kv:     m["map_tuple3_kv"],
		MapTuple3Tuple:  m["map_tuple3_tuple"],
		MapTuple3Entry:  m["map_tuple3_entry"],
		MapTuple4Kv:     m["map_tuple4_kv"],
		MapTuple4Tuple:  m["map_tuple4_tuple"],
		MapTuple4Entry:  m["map_tuple4_entry"],
		MapTuple5Kv:     m["map_tuple5_kv"],
		MapTuple5Tuple:  m["map_tuple5_tuple"],
		MapTuple5Entry:  m["map_tuple5_entry"],
		MapTuple6Kv:     m["map_tuple6_kv"],
		MapTuple6Tuple:  m["map_tuple6_tuple"],
		MapTuple6Entry:  m["map_tuple6_entry"],
		MapListKv:       m["map_list_kv"],
		MapListItem:     m["map_list_item"],
		MapListEntry:    m["map_list_entry"],
		ListListList:       m["list_list_list"],
		ListListItem:       m["list_list_item"],
		ListListListOuter:  m["list_list_list_outer"],
		ListListListMiddle: m["list_list_list_middle"],
		ListListListItem:   m["list_list_list_item"],
		ListMapList:     m["list_map_list"],
		ListMapEntry:    m["list_map_entry"],
		ListMapKv:       m["list_map_kv"],
		MapMapKv:        m["map_map_kv"],
		MapMapEntry:     m["map_map_entry"],
		MapMapInnerKv:   m["map_map_inner_kv"],
		MapMapInnerEntry: m["map_map_inner_entry"],
	}
	cfg.fillDefaults()
	return cfg
}

// 从 XML 根元素属性构建 SepConfig（attr 名以 sep_ 开头）
func sepFromXMLAttrs(attrs map[string]string) SepConfig {
	cfg := SepConfig{
		List:     attrs["sep_list"],
		Set:      attrs["sep_set"],
		StructField:     attrs["sep_struct_field"],
		ListStructList:  attrs["sep_list_struct_list"],
		ListStructField: attrs["sep_list_struct_field"],
		Tuple2:   attrs["sep_tuple2"],
		Tuple3:   attrs["sep_tuple3"],
		Tuple4:   attrs["sep_tuple4"],
		MapKv:    attrs["sep_map_kv"],
		MapEntry: attrs["sep_map_entry"],
	}
	cfg.fillDefaults()
	return cfg
}
