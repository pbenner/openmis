// Read-only inspection helper for the explicitly supplied pinned native classpath.
import ch.systemsx.cisd.openbis.generic.shared.basic.dto.RoleWithHierarchy;

public final class InspectOpenbisRoles {
    public static void main(String[] args) {
        for (RoleWithHierarchy role : RoleWithHierarchy.values()) {
            System.out.println(role.name() + "=" + role.getRoles());
        }
    }
}
