package ch.systemsx.cisd.openbis.generic.server.business.bo.common;

import java.sql.Array;
import java.sql.SQLException;
import java.util.function.Function;
import java.util.function.IntFunction;

/**
 * Method donor only: never load this incomplete class into openBIS.
 * PatchHistoryArrays installs only convertToArray into the checksum-pinned class,
 * retaining the original public binding and all four original element converters.
 */
public class HistoryPropertyRecordDataObjectBinding {
    private <T> T[] convertToArray(Array array, Function<? super Object, T> converter,
            IntFunction<T[]> arrayConstructor) throws SQLException {
        if (array == null) {
            return null;
        }
        Object[] values = (Object[]) array.getArray();
        T[] converted = arrayConstructor.apply(values.length);
        for (int i = 0; i < values.length; i++) {
            converted[i] = values[i] == null ? null : converter.apply(values[i]);
        }
        return converted;
    }
}
