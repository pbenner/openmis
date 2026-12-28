import java.lang.reflect.Proxy;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Date;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TimeZone;
import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import org.hibernate.Session;
import org.hibernate.SessionFactory;
import org.hibernate.query.NativeQuery;
import ch.systemsx.cisd.openbis.generic.server.dataaccess.db.PermIdDAO;

/** Execute the real bundled DAO with explicit clock/sequence inputs, no database.
 * The proxy records the native sequence SQL; it cannot execute arbitrary queries.
 */
public final class NativeIdentifierOracle {
    @SuppressWarnings("unchecked")
    private static <T> T proxy(Class<T> type, java.lang.reflect.InvocationHandler handler) {
        return (T) Proxy.newProxyInstance(type.getClassLoader(), new Class<?>[] {type}, handler);
    }
    private static final class IdentifierDao extends PermIdDAO {
        private final Date timestamp;
        IdentifierDao(SessionFactory factory, long millis) {super(factory); timestamp = new Date(millis);}
        @Override protected Date getTransactionTimeStamp() {return timestamp;}
    }
    public static void main(String[] args) throws Exception {
        ObjectMapper mapper = new ObjectMapper();
        JsonNode cases = mapper.readTree(Files.readString(Path.of(args[0])));
        List<Map<String,Object>> observations = new ArrayList<>();
        TimeZone.setDefault(TimeZone.getTimeZone("UTC"));
        for (JsonNode item : cases) {
            long sequence = item.get("sequence").longValue();
            List<String> queries = new ArrayList<>();
            NativeQuery<?> query = proxy(NativeQuery.class, (p,m,a) -> {
                if (m.getName().equals("getSingleResult")) return sequence;
                throw new IllegalStateException("Unexpected native query method: " + m.getName());
            });
            Session session = proxy(Session.class, (p,m,a) -> {
                if (m.getName().equals("createNativeQuery")) {queries.add((String)a[0]); return query;}
                throw new IllegalStateException("Unexpected native session method: " + m.getName());
            });
            SessionFactory factory = proxy(SessionFactory.class, (p,m,a) -> {
                if (m.getName().equals("getCurrentSession")) return session;
                throw new IllegalStateException("Unexpected native factory method: " + m.getName());
            });
            String result = new IdentifierDao(factory,item.get("epoch_millis").longValue()).createPermId();
            Map<String,Object> row = new LinkedHashMap<>();
            row.put("id", item.get("id").textValue());
            row.put("epoch_millis", item.get("epoch_millis").longValue());
            row.put("sequence", sequence);
            row.put("zone", "UTC"); row.put("accepted", true);
            row.put("normalized", result); row.put("native_queries", queries);
            observations.add(row);
        }
        mapper.writerWithDefaultPrettyPrinter().writeValue(Path.of(args[1]).toFile(), observations);
        System.exit(0);
    }
}
