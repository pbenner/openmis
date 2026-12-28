import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeSet;
import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import ch.systemsx.cisd.openbis.generic.server.authorization.annotation.RolesAllowed;
import ch.systemsx.cisd.openbis.generic.shared.basic.dto.RoleWithHierarchy;

/** Read the real executable role annotations and native hierarchy expansion.
 * This does not claim to execute the separate scope guards or capability checks.
 */
public final class NativePermissionOracle {
    public static void main(String[] args) throws Exception {
        ObjectMapper mapper = new ObjectMapper();
        JsonNode cases = mapper.readTree(Files.readString(Path.of(args[0])));
        List<Map<String,Object>> observations = new ArrayList<>();
        Map<String,String> names = Map.of(
            "space", "Space", "project", "Project", "experiment", "Experiment",
            "sample", "Sample", "dataset", "DataSet", "deletion", "Deletion");
        for (JsonNode item : cases) {
            String kind = item.get("kind").textValue();
            String action = item.get("action").textValue();
            if (!names.containsKey(kind) || !List.of("Create", "Update", "Delete", "Revert", "Archive", "Unarchive").contains(action))
                throw new IllegalArgumentException("Unsupported permission probe");
            String className = "ch.ethz.sis.openbis.generic.server.asapi.v3.executor."
                + kind + "." + names.get(kind) + "AuthorizationExecutor";
            Method method = java.util.Arrays.stream(Class.forName(className).getDeclaredMethods())
                .filter(m -> m.getName().equals("can" + action) && m.getParameterCount() > 1)
                .findFirst().orElseThrow();
            RolesAllowed allowed = method.getAnnotation(RolesAllowed.class);
            TreeSet<String> declared = new TreeSet<>(), expanded = new TreeSet<>();
            for (RoleWithHierarchy role : allowed.value()) {
                declared.add(role.name());
                for (RoleWithHierarchy grant : role.getRoles()) expanded.add(grant.name());
            }
            Map<String,Object> row = new LinkedHashMap<>();
            row.put("id", item.get("id").textValue());
            row.put("kind", kind); row.put("action", action);
            row.put("native_class", className); row.put("accepted", true);
            row.put("declared_roles", declared); row.put("expanded_roles", expanded);
            observations.add(row);
        }
        mapper.writerWithDefaultPrettyPrinter().writeValue(Path.of(args[1]).toFile(), observations);
        System.exit(0);
    }
}
