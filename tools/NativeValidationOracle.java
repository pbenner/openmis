// Development evidence only: invokes the checksum-pinned native validator.
// It receives explicit case/output files and has no database connection.
import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import ch.systemsx.cisd.common.exceptions.UserFailureException;
import ch.systemsx.cisd.openbis.generic.server.dataaccess.validators.PropertyValidator;
import ch.systemsx.cisd.openbis.generic.server.CommonServiceProvider;
import ch.ethz.sis.openbis.generic.server.sharedapi.v3.json.GenericObjectMapper;
import org.springframework.context.support.StaticApplicationContext;
import ch.systemsx.cisd.openbis.generic.shared.basic.dto.DataTypeCode;
import ch.systemsx.cisd.openbis.generic.shared.dto.DataTypePE;
import ch.systemsx.cisd.openbis.generic.shared.dto.PropertyTypePE;
import java.io.Serializable;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.Locale;
import java.util.TimeZone;

public final class NativeValidationOracle {
    public static void main(String[] args) throws Exception {
        if (args.length != 2) throw new IllegalArgumentException("Explicit cases and fresh output required");
        Locale.setDefault(Locale.ROOT);
        TimeZone.setDefault(TimeZone.getTimeZone("UTC"));
        Path input = Path.of(args[0]);
        Path output = Path.of(args[1]);
        if (!input.isAbsolute() || !output.isAbsolute() || Files.size(input) > 1048576)
            throw new IllegalArgumentException("Bounded absolute evidence paths required");
        ObjectMapper mapper = new ObjectMapper();
        JsonNode cases = mapper.readTree(input.toFile());
        if (!cases.isArray() || cases.isEmpty() || cases.size() > 1024)
            throw new IllegalArgumentException("Invalid native probe cases");
        var results = new ArrayList<Object>();
        // Exact mapper bean from the pinned genericApplicationContext.xml. Only
        // this pure mapper is registered; no database/service context is started.
        StaticApplicationContext context = new StaticApplicationContext();
        context.getBeanFactory().registerSingleton("objectMapper-v3", new GenericObjectMapper());
        CommonServiceProvider.setApplicationContext(context);
        PropertyValidator validator = new PropertyValidator();
        for (JsonNode probe : cases) {
            DataTypePE datatype = new DataTypePE();
            datatype.setCode(DataTypeCode.valueOf(probe.get("datatype").textValue()));
            PropertyTypePE property = new PropertyTypePE();
            property.setManagedInternally(false);
            property.setCode("OPENMIS_NATIVE_PROBE");
            property.setLabel("Native validation probe");
            property.setType(datatype);
            var result = new LinkedHashMap<String,Object>();
            result.put("id", probe.get("id").textValue());
            result.put("datatype", probe.get("datatype").textValue());
            result.put("input", probe.get("value"));
            Serializable value = probe.get("value").textValue();
            if (value == null) throw new IllegalArgumentException("Native text input required");
            try {
                Serializable normalized = validator.validatePropertyValue(property, value);
                result.put("accepted", true);
                result.put("normalized", normalized);
            } catch (UserFailureException failure) {
                result.put("accepted", false);
                result.put("native_error", failure.getClass().getName());
                result.put("message", failure.getMessage());
            }
            // Unexpected linkage/runtime errors abort the evidence run. They are
            // never represented as a successful negative validation case.
            results.add(result);
        }
        Files.write(output, mapper.writerWithDefaultPrettyPrinter().writeValueAsBytes(results),
                StandardOpenOption.CREATE_NEW, StandardOpenOption.WRITE);
        context.close();
        // Native validator libraries start maintenance threads. This isolated
        // evidence process has finished and deliberately terminates them.
        System.exit(0);
    }
}
