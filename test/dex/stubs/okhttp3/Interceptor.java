package okhttp3;

public interface Interceptor {
    Response intercept(Chain chain);

    interface Chain {
        Request request();

        Response proceed(Request request);
    }
}
