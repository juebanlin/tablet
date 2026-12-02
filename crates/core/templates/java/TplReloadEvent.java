package {{PACKAGE}};

import java.util.*;

/**
 * 配置表重载事件。
 *
 * <p>单表/常量替换时发 {@link Kind#TABLE} / {@link Kind#CONST}；
 * 一次重载操作（init、reload、reloadConfigs、restoreCache）结束时发一次
 * {@link Kind#FINISHED}。跨表缓存只应处理 FINISHED，避免批量更新时被逐表事件
 * 触发多次、或在 init 过程中读到尚未加载完的数据。</p>
 */
public final class TplReloadEvent {
    public enum Kind {
        /** 单张表的数据已替换完成 */
        TABLE,
        /** 常量表的数据已替换完成 */
        CONST,
        /** 一次重载操作结束（所有表已替换完成） */
        FINISHED
    }

    private final Kind kind;
    /** TABLE / CONST 对应的类；FINISHED 为 null */
    private final Class<?> clazz;
    /** TABLE / CONST 对应的表名；FINISHED 为 null */
    private final String key;
    /** FINISHED：true = init / 全量替换 / 回滚；false = 单表或批量热更 */
    private final boolean full;
    /** FINISHED：本次实际替换完成的类（表和常量）；TABLE / CONST：只含自身 */
    private final Set<Class<?>> changed;

    private TplReloadEvent(Kind kind, Class<?> clazz, String key, boolean full, Set<Class<?>> changed) {
        this.kind = kind;
        this.clazz = clazz;
        this.key = key;
        this.full = full;
        this.changed = Collections.unmodifiableSet(new LinkedHashSet<>(changed));
    }

    static TplReloadEvent table(Class<?> clazz, String key) {
        return new TplReloadEvent(Kind.TABLE, clazz, key, false, Collections.singleton(clazz));
    }

    static TplReloadEvent constant(Class<?> clazz, String key) {
        return new TplReloadEvent(Kind.CONST, clazz, key, false, Collections.singleton(clazz));
    }

    static TplReloadEvent finished(boolean full, Set<Class<?>> changed) {
        return new TplReloadEvent(Kind.FINISHED, null, null, full, changed);
    }

    public Kind getKind() {
        return kind;
    }

    public boolean isTable() {
        return kind == Kind.TABLE;
    }

    public boolean isConst() {
        return kind == Kind.CONST;
    }

    public boolean isFinished() {
        return kind == Kind.FINISHED;
    }

    public Class<?> getClazz() {
        return clazz;
    }

    public String getKey() {
        return key;
    }

    public boolean isFull() {
        return full;
    }

    public Set<Class<?>> getChanged() {
        return changed;
    }

    /**
     * 本次事件是否影响给定依赖。
     *
     * <p>只对 FINISHED 有意义：full 为 true，或本次变更与依赖有交集时返回 true。
     * 非 FINISHED 事件一律返回 false——跨表缓存不应在逐表事件上重建。</p>
     */
    public boolean affects(Class<?>... dependencies) {
        if (kind != Kind.FINISHED) {
            return false;
        }
        if (full) {
            return true;
        }
        if (dependencies == null || dependencies.length == 0) {
            return false;
        }
        for (Class<?> dependency : dependencies) {
            if (dependency != null && changed.contains(dependency)) {
                return true;
            }
        }
        return false;
    }
}
