package test;

import eu.kanade.tachiyomi.source.model.MangasPage;
import eu.kanade.tachiyomi.source.online.HttpSource;
import java.io.IOException;
import java.io.InputStream;
import java.net.URL;
import java.util.ArrayList;
import kotlin.io.ByteStreamsKt;
import kotlin.io.TextStreamsKt;
import okhttp3.Interceptor;
import okhttp3.OkHttpClient;
import okhttp3.Request;
import okhttp3.Response;

/**
 * Source for test/interceptors.test.mjs and test/resources.test.mjs;
 * `popular(page)` picks a scenario and the test reads the requests that reach
 * `http`.
 *
 * Rebuild ../interceptors.dex with a JDK and R8 (com.android.tools:r8):
 *   javac --release 8 -d out $(find stubs src -name '*.java')
 *   java -cp r8.jar com.android.tools.r8.D8 --min-api 26 --output out out/test/*.class
 */
public class ProbeSource extends HttpSource {
    /** Appends a header, so running twice for one request shows up twice. */
    static class Add implements Interceptor {
        final String name;

        Add(String name) {
            this.name = name;
        }

        public Response intercept(Chain chain) {
            return chain.proceed(chain.request().newBuilder().addHeader(name, "1").build());
        }
    }

    static class Retry implements Interceptor {
        public Response intercept(Chain chain) {
            Request request = chain.request();
            chain.proceed(request).close();
            return chain.proceed(request);
        }
    }

    public String getName() {
        return "Probe";
    }

    public String getLang() {
        return "en";
    }

    public String getBaseUrl() {
        return "https://probe.test";
    }

    public long getId() {
        return 77;
    }

    public boolean getSupportsLatest() {
        return false;
    }

    private static Request get(String path) {
        return new Request.Builder().url("https://probe.test" + path).build();
    }

    private static String text(byte[] bytes) {
        return new String(bytes);
    }

    private static String text(InputStream stream) {
        return stream == null ? "null" : text(ByteStreamsKt.readBytes(stream));
    }

    private static Request resources() {
        Class<?> type = ProbeSource.class;
        URL absolute = type.getResource("/assets/a.txt");
        String network;
        try {
            network = text(new URL("https://probe.test/a.txt").openStream());
        } catch (IOException e) {
            network = "IOException";
        }
        return get("/resources?path=" + absolute.getPath()
                + "&host=" + absolute.getHost().length()
                + "&absolute=" + text(TextStreamsKt.readBytes(absolute))
                + "&relative=" + text(TextStreamsKt.readBytes(type.getResource("b.txt")))
                + "&stream=" + text(type.getResourceAsStream("/assets/a.txt"))
                + "&relativeStream=" + text(type.getResourceAsStream("b.txt"))
                + "&missing=" + (type.getResource("/b.txt") == null)
                + "&missingStream=" + text(type.getResourceAsStream("assets/a.txt"))
                + "&network=" + network);
    }

    public Request popularMangaRequest(int page) {
        if (page == 4) {
            return resources();
        }
        Add app = new Add("X-App");
        Add net = new Add("X-Net");
        OkHttpClient.Builder builder = getNetwork().getClient().newBuilder();
        if (page == 1) {
            builder.addInterceptor(new Retry());
        }
        OkHttpClient client = builder.addInterceptor(app).addNetworkInterceptor(net).build();
        OkHttpClient.Builder copy = client.newBuilder();
        if (page == 1) {
            client.newCall(get("/retry")).execute();
        } else if (page == 2) {
            String lists = "/lists?app=" + copy.interceptors().contains(app) + copy.interceptors().contains(net)
                    + "&net=" + copy.networkInterceptors().contains(app) + copy.networkInterceptors().contains(net)
                    + "&nets=" + copy.networkInterceptors().size();
            copy.build().newCall(get(lists)).execute();
        } else {
            copy.interceptors().remove(app);
            copy.networkInterceptors().remove(net);
            copy.build().newCall(get("/copy")).execute();
            client.newCall(get("/original")).execute();
        }
        return get("/done");
    }

    public MangasPage popularMangaParse(Response response) {
        return new MangasPage(new ArrayList<>(), false);
    }
}
