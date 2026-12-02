package {{PACKAGE}};

/**
 * 配置表重载监听器。
 *
 * <p>单表缓存处理 {@link TplReloadEvent.Kind#TABLE} / {@link TplReloadEvent.Kind#CONST}；
 * 依赖多张表的缓存只处理 {@link TplReloadEvent.Kind#FINISHED}，并用
 * {@code TplReloadEvent.affects(...)} 判断依赖是否变化。</p>
 *
 * <p>回调在数据替换完成后、重载线程上同步执行；实现应避免阻塞，并自行保证线程安全。
 * 回调抛出的异常会被记录日志，不会中断重载过程。</p>
 */
@FunctionalInterface
public interface ITplReloadListener {
    void onReload(TplReloadEvent event);
}
