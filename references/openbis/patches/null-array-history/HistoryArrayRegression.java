import ch.ethz.sis.openbis.generic.server.asapi.v3.translator.history.HistoryPropertyRecord;
import ch.systemsx.cisd.openbis.generic.server.business.bo.common.HistoryPropertyRecordDataObjectBinding;
import java.lang.reflect.Proxy;
import java.sql.Array;
import java.sql.ResultSet;
import java.util.Arrays;

/** Exercises the original public JDBC binding, including its original converters. */
public final class HistoryArrayRegression {
    private static int passed;
    private static int failed;

    private static ResultSet resultSet(String field, Object[] values) {
        Array array = values == null ? null : (Array) Proxy.newProxyInstance(
            HistoryArrayRegression.class.getClassLoader(), new Class<?>[] {Array.class},
            (proxy, method, args) -> {
                if (method.getName().equals("getArray")) return values;
                throw new UnsupportedOperationException(method.getName());
            });
        return (ResultSet) Proxy.newProxyInstance(
            HistoryArrayRegression.class.getClassLoader(), new Class<?>[] {ResultSet.class},
            (proxy, method, args) -> switch (method.getName()) {
                case "getLong" -> 1L;
                case "getString", "getTimestamp" -> null;
                case "getArray" -> field.equals(args[0]) ? array : null;
                default -> throw new UnsupportedOperationException(method.getName());
            });
    }

    private static void check(String field, String label, Object[] input, Object[] expected) {
        try {
            HistoryPropertyRecord value = new HistoryPropertyRecord();
            new HistoryPropertyRecordDataObjectBinding().unmarshall(resultSet(field, input), value);
            Object[] actual = (Object[]) HistoryPropertyRecord.class.getField(field).get(value);
            if (!Arrays.deepEquals(expected, actual)) throw new AssertionError("Array values differ");
            passed++;
            System.out.println("PASS " + field + "/" + label);
        } catch (Exception | AssertionError error) {
            failed++;
            System.out.println("FAIL " + field + "/" + label + " " + error.getClass().getName());
        }
    }

    private static void invalidNumber(String field) throws Exception {
        try {
            new HistoryPropertyRecordDataObjectBinding().unmarshall(
                resultSet(field, new Object[] {"invalid-number"}), new HistoryPropertyRecord());
            failed++;
            System.out.println("FAIL " + field + "/invalid-number accepted");
        } catch (NumberFormatException expected) {
            passed++;
            System.out.println("PASS " + field + "/invalid-number rejected");
        }
    }

    public static void main(String[] args) throws Exception {
        String[] fields = {"integerArrayPropertyValue", "realArrayPropertyValue",
            "stringArrayPropertyValue", "timestampArrayPropertyValue"};
        Object[][] mixed = {
            {null, -2L, 9007199254740993L, null},
            {null, -1.25, 0.0, 1000.0, null},
            {null, "", "ü", null},
            {null, "2026-01-02 03:04:05.123456", null}
        };
        for (int i = 0; i < fields.length; i++) {
            check(fields[i], "absent", null, null);
            check(fields[i], "empty", new Object[0], new Object[0]);
            check(fields[i], "all-null", new Object[] {null, null}, new Object[] {null, null});
            check(fields[i], "mixed", mixed[i], mixed[i]);
        }
        invalidNumber(fields[0]);
        invalidNumber(fields[1]);
        System.out.println("RESULT passed=" + passed + " failed=" + failed);
        if (failed != 0) System.exit(1);
    }
}
