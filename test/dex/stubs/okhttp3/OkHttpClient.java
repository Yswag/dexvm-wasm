package okhttp3;

public class OkHttpClient {
    public Builder newBuilder() {
        return null;
    }

    public Call newCall(Request request) {
        return null;
    }

    public static class Builder {
        public Builder addInterceptor(Interceptor interceptor) {
            return this;
        }

        public Builder addNetworkInterceptor(Interceptor interceptor) {
            return this;
        }

        public java.util.List<Interceptor> interceptors() {
            return null;
        }

        public java.util.List<Interceptor> networkInterceptors() {
            return null;
        }

        public OkHttpClient build() {
            return null;
        }
    }
}
