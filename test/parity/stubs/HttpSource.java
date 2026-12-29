package eu.kanade.tachiyomi.source.online;

/** Just enough of the extension library to compile ParitySource. */
public abstract class HttpSource {
    public abstract String getName();

    public abstract String getLang();

    public abstract String getBaseUrl();

    public abstract long getId();

    public abstract boolean getSupportsLatest();

    public eu.kanade.tachiyomi.network.NetworkHelper getNetwork() {
        return null;
    }

    public abstract okhttp3.Request popularMangaRequest(int page);

    public abstract eu.kanade.tachiyomi.source.model.MangasPage popularMangaParse(okhttp3.Response response);
}
