package {{PACKAGE}}.types;

public class Tuple5<T1, T2, T3, T4, T5> {
    public final T1 v1;
    public final T2 v2;
    public final T3 v3;
    public final T4 v4;
    public final T5 v5;

    public Tuple5(T1 v1, T2 v2, T3 v3, T4 v4, T5 v5) {
        this.v1 = v1;
        this.v2 = v2;
        this.v3 = v3;
        this.v4 = v4;
        this.v5 = v5;
    }

    @Override
    public String toString() {
        return "(" + v1 + ", " + v2 + ", " + v3 + ", " + v4 + ", " + v5 + ")";
    }
}
