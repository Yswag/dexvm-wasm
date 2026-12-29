//! Supertypes of the host classes that `SHIM_CLASSES` leaves out, taken from the
//! real JDK, Kotlin, OkHttp and jsoup classes. Casts and `is` checks need them;
//! no methods are implied.

/// `(class, supertypes)`, sorted by class.
pub(crate) const SUPERTYPES: &[(&str, &[&str])] = &[
    ("Ljava/io/BufferedInputStream;", &["Ljava/io/FilterInputStream;"]),
    ("Ljava/io/BufferedOutputStream;", &["Ljava/io/FilterOutputStream;"]),
    ("Ljava/io/BufferedReader;", &["Ljava/io/Reader;"]),
    ("Ljava/io/ByteArrayInputStream;", &["Ljava/lang/AutoCloseable;"]),
    ("Ljava/io/ByteArrayOutputStream;", &["Ljava/io/OutputStream;"]),
    ("Ljava/io/Closeable;", &["Ljava/lang/AutoCloseable;"]),
    (
        "Ljava/io/File;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
        ],
    ),
    ("Ljava/io/FileOutputStream;", &["Ljava/io/OutputStream;"]),
    ("Ljava/io/FilterInputStream;", &["Ljava/io/InputStream;"]),
    ("Ljava/io/FilterOutputStream;", &["Ljava/io/OutputStream;"]),
    ("Ljava/io/InputStream;", &["Ljava/lang/AutoCloseable;"]),
    ("Ljava/io/InputStreamReader;", &["Ljava/io/Reader;"]),
    (
        "Ljava/io/OutputStream;",
        &[
            "Ljava/io/Closeable;",
            "Ljava/io/Flushable;",
        ],
    ),
    ("Ljava/io/PrintStream;", &["Ljava/io/FilterOutputStream;"]),
    ("Ljava/io/Reader;", &["Ljava/io/Closeable;"]),
    ("Ljava/lang/Boolean;", &["Ljava/io/Serializable;"]),
    ("Ljava/lang/Character;", &["Ljava/io/Serializable;"]),
    ("Ljava/lang/IllegalAccessException;", &["Ljava/lang/Exception;"]),
    ("Ljava/lang/InheritableThreadLocal;", &["Ljava/lang/ThreadLocal;"]),
    ("Ljava/lang/InstantiationException;", &["Ljava/lang/Exception;"]),
    ("Ljava/lang/LinkageError;", &["Ljava/lang/Error;"]),
    ("Ljava/lang/NoClassDefFoundError;", &["Ljava/lang/LinkageError;"]),
    ("Ljava/lang/NoSuchFieldError;", &["Ljava/lang/LinkageError;"]),
    ("Ljava/lang/NoSuchMethodError;", &["Ljava/lang/LinkageError;"]),
    ("Ljava/lang/NoSuchMethodException;", &["Ljava/lang/Exception;"]),
    (
        "Ljava/lang/StringBuffer;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Appendable;",
            "Ljava/lang/CharSequence;",
            "Ljava/lang/Comparable;",
        ],
    ),
    (
        "Ljava/lang/StringBuilder;",
        &[
            "Ljava/lang/Appendable;",
            "Ljava/lang/Comparable;",
        ],
    ),
    ("Ljava/lang/Thread;", &["Ljava/lang/Runnable;"]),
    ("Ljava/lang/annotation/Retention;", &["Ljava/lang/annotation/Annotation;"]),
    ("Ljava/lang/annotation/RetentionPolicy;", &["Ljava/lang/Enum;"]),
    ("Ljava/lang/ref/SoftReference;", &["Ljava/lang/ref/Reference;"]),
    ("Ljava/lang/reflect/AccessibleObject;", &["Ljava/lang/reflect/AnnotatedElement;"]),
    ("Ljava/lang/reflect/Constructor;", &["Ljava/lang/reflect/GenericDeclaration;"]),
    ("Ljava/lang/reflect/Field;", &["Ljava/lang/reflect/AnnotatedElement;"]),
    ("Ljava/lang/reflect/GenericDeclaration;", &["Ljava/lang/reflect/AnnotatedElement;"]),
    ("Ljava/lang/reflect/InvocationTargetException;", &["Ljava/lang/Exception;"]),
    (
        "Ljava/lang/reflect/Method;",
        &[
            "Ljava/lang/reflect/AccessibleObject;",
            "Ljava/lang/reflect/GenericDeclaration;",
        ],
    ),
    ("Ljava/lang/reflect/Proxy;", &["Ljava/io/Serializable;"]),
    (
        "Ljava/math/BigDecimal;",
        &[
            "Ljava/lang/Comparable;",
            "Ljava/lang/Number;",
        ],
    ),
    (
        "Ljava/math/BigInteger;",
        &[
            "Ljava/lang/Comparable;",
            "Ljava/lang/Number;",
        ],
    ),
    ("Ljava/math/RoundingMode;", &["Ljava/lang/Enum;"]),
    ("Ljava/net/ConnectException;", &["Ljava/net/SocketException;"]),
    ("Ljava/net/InetAddress;", &["Ljava/io/Serializable;"]),
    ("Ljava/net/InetSocketAddress;", &["Ljava/net/SocketAddress;"]),
    ("Ljava/net/Socket;", &["Ljava/io/Closeable;"]),
    ("Ljava/net/SocketAddress;", &["Ljava/io/Serializable;"]),
    ("Ljava/net/SocketException;", &["Ljava/io/IOException;"]),
    (
        "Ljava/net/URI;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
        ],
    ),
    ("Ljava/net/URL;", &["Ljava/io/Serializable;"]),
    ("Ljava/nio/ByteBuffer;", &["Ljava/lang/Comparable;"]),
    (
        "Ljava/nio/CharBuffer;",
        &[
            "Ljava/lang/Appendable;",
            "Ljava/lang/CharSequence;",
            "Ljava/lang/Comparable;",
        ],
    ),
    ("Ljava/security/AccessControlException;", &["Ljava/lang/SecurityException;"]),
    ("Ljava/security/DigestException;", &["Ljava/security/GeneralSecurityException;"]),
    ("Ljava/security/InvalidKeyException;", &["Ljava/security/KeyException;"]),
    ("Ljava/security/Key;", &["Ljava/io/Serializable;"]),
    ("Ljava/security/KeyPair;", &["Ljava/io/Serializable;"]),
    ("Ljava/security/MessageDigest;", &["Ljava/security/MessageDigestSpi;"]),
    ("Ljava/security/Permission;", &["Ljava/io/Serializable;"]),
    ("Ljava/security/PrivateKey;", &["Ljava/io/Serializable;"]),
    ("Ljava/security/PublicKey;", &["Ljava/io/Serializable;"]),
    ("Ljava/security/SecureRandom;", &["Ljava/util/Random;"]),
    ("Ljava/security/interfaces/ECPrivateKey;", &["Ljava/io/Serializable;"]),
    ("Ljava/security/interfaces/ECPublicKey;", &["Ljava/io/Serializable;"]),
    ("Ljava/security/spec/MGF1ParameterSpec;", &["Ljava/security/spec/AlgorithmParameterSpec;"]),
    ("Ljava/security/spec/PKCS8EncodedKeySpec;", &["Ljava/security/spec/EncodedKeySpec;"]),
    ("Ljava/security/spec/RSAKeyGenParameterSpec;", &["Ljava/security/spec/AlgorithmParameterSpec;"]),
    ("Ljava/text/CharacterIterator;", &["Ljava/lang/Cloneable;"]),
    (
        "Ljava/text/Collator;",
        &[
            "Ljava/lang/Cloneable;",
            "Ljava/util/Comparator;",
        ],
    ),
    ("Ljava/text/DateFormat;", &["Ljava/text/Format;"]),
    (
        "Ljava/text/DecimalFormat;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Cloneable;",
        ],
    ),
    (
        "Ljava/text/DecimalFormatSymbols;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Cloneable;",
        ],
    ),
    (
        "Ljava/text/Format;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Cloneable;",
        ],
    ),
    ("Ljava/text/Normalizer$Form;", &["Ljava/lang/Enum;"]),
    (
        "Ljava/text/NumberFormat;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Cloneable;",
        ],
    ),
    ("Ljava/text/SimpleDateFormat;", &["Ljava/text/Format;"]),
    ("Ljava/text/StringCharacterIterator;", &["Ljava/text/CharacterIterator;"]),
    ("Ljava/time/DayOfWeek;", &["Ljava/time/temporal/TemporalAccessor;"]),
    (
        "Ljava/time/Instant;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
            "Ljava/time/temporal/TemporalAccessor;",
        ],
    ),
    (
        "Ljava/time/LocalDate;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/time/chrono/ChronoLocalDate;",
        ],
    ),
    (
        "Ljava/time/LocalDateTime;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/time/chrono/ChronoLocalDateTime;",
        ],
    ),
    (
        "Ljava/time/LocalTime;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
            "Ljava/time/temporal/TemporalAccessor;",
        ],
    ),
    (
        "Ljava/time/MonthDay;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
            "Ljava/time/temporal/TemporalAccessor;",
        ],
    ),
    (
        "Ljava/time/OffsetDateTime;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
            "Ljava/time/temporal/TemporalAccessor;",
        ],
    ),
    (
        "Ljava/time/Year;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
            "Ljava/time/temporal/TemporalAccessor;",
        ],
    ),
    (
        "Ljava/time/YearMonth;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
            "Ljava/time/temporal/TemporalAccessor;",
        ],
    ),
    ("Ljava/time/ZoneId;", &["Ljava/io/Serializable;"]),
    (
        "Ljava/time/ZoneOffset;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
            "Ljava/time/temporal/TemporalAccessor;",
        ],
    ),
    (
        "Ljava/time/ZonedDateTime;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/time/chrono/ChronoZonedDateTime;",
        ],
    ),
    (
        "Ljava/time/chrono/ChronoLocalDate;",
        &[
            "Ljava/lang/Comparable;",
            "Ljava/time/temporal/TemporalAccessor;",
        ],
    ),
    (
        "Ljava/time/chrono/ChronoLocalDateTime;",
        &[
            "Ljava/lang/Comparable;",
            "Ljava/time/temporal/TemporalAccessor;",
        ],
    ),
    (
        "Ljava/time/chrono/ChronoZonedDateTime;",
        &[
            "Ljava/lang/Comparable;",
            "Ljava/time/temporal/TemporalAccessor;",
        ],
    ),
    (
        "Ljava/time/temporal/ChronoField;",
        &[
            "Ljava/lang/Enum;",
            "Ljava/time/temporal/TemporalField;",
        ],
    ),
    (
        "Ljava/time/temporal/ChronoUnit;",
        &[
            "Ljava/lang/Enum;",
            "Ljava/time/temporal/TemporalUnit;",
        ],
    ),
    ("Ljava/util/ArrayDeque;", &["Ljava/util/Queue;"]),
    (
        "Ljava/util/Calendar;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Cloneable;",
            "Ljava/lang/Comparable;",
        ],
    ),
    ("Ljava/util/Deque;", &["Ljava/util/Queue;"]),
    (
        "Ljava/util/EnumSet;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Cloneable;",
            "Ljava/util/AbstractSet;",
        ],
    ),
    ("Ljava/util/GregorianCalendar;", &["Ljava/util/Calendar;"]),
    (
        "Ljava/util/Hashtable;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Cloneable;",
            "Ljava/util/Map;",
        ],
    ),
    ("Ljava/util/Properties;", &["Ljava/util/Hashtable;"]),
    ("Ljava/util/PropertyResourceBundle;", &["Ljava/util/ResourceBundle;"]),
    ("Ljava/util/Queue;", &["Ljava/util/Collection;"]),
    ("Ljava/util/ServiceConfigurationError;", &["Ljava/lang/Error;"]),
    ("Ljava/util/ServiceLoader;", &["Ljava/lang/Iterable;"]),
    ("Ljava/util/StringTokenizer;", &["Ljava/util/Enumeration;"]),
    ("Ljava/util/TreeMap;", &["Ljava/util/NavigableMap;"]),
    (
        "Ljava/util/TreeSet;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Cloneable;",
            "Ljava/util/AbstractSet;",
            "Ljava/util/NavigableSet;",
        ],
    ),
    (
        "Ljava/util/UUID;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
        ],
    ),
    ("Ljava/util/WeakHashMap;", &["Ljava/util/AbstractMap;"]),
    (
        "Ljava/util/concurrent/ConcurrentHashMap;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/util/AbstractMap;",
            "Ljava/util/concurrent/ConcurrentMap;",
        ],
    ),
    ("Ljava/util/concurrent/ConcurrentMap;", &["Ljava/util/Map;"]),
    (
        "Ljava/util/concurrent/CopyOnWriteArrayList;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Cloneable;",
            "Ljava/util/List;",
            "Ljava/util/RandomAccess;",
        ],
    ),
    ("Ljava/util/concurrent/ExecutionException;", &["Ljava/lang/Exception;"]),
    ("Ljava/util/concurrent/ExecutorService;", &["Ljava/util/concurrent/Executor;"]),
    ("Ljava/util/concurrent/ForkJoinPool;", &["Ljava/util/concurrent/ExecutorService;"]),
    (
        "Ljava/util/concurrent/LinkedBlockingQueue;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/util/AbstractCollection;",
            "Ljava/util/Queue;",
        ],
    ),
    ("Ljava/util/concurrent/Semaphore;", &["Ljava/io/Serializable;"]),
    ("Ljava/util/concurrent/TimeUnit;", &["Ljava/lang/Enum;"]),
    ("Ljava/util/concurrent/TimeoutException;", &["Ljava/lang/Exception;"]),
    ("Ljava/util/concurrent/atomic/AtomicBoolean;", &["Ljava/io/Serializable;"]),
    ("Ljava/util/concurrent/atomic/AtomicInteger;", &["Ljava/lang/Number;"]),
    ("Ljava/util/concurrent/atomic/AtomicLong;", &["Ljava/lang/Number;"]),
    ("Ljava/util/concurrent/atomic/AtomicReference;", &["Ljava/io/Serializable;"]),
    ("Ljava/util/concurrent/atomic/AtomicReferenceArray;", &["Ljava/io/Serializable;"]),
    ("Ljava/util/concurrent/locks/ReentrantReadWriteLock$ReadLock;", &["Ljava/io/Serializable;"]),
    ("Ljava/util/concurrent/locks/ReentrantReadWriteLock$WriteLock;", &["Ljava/io/Serializable;"]),
    ("Ljava/util/concurrent/locks/ReentrantReadWriteLock;", &["Ljava/io/Serializable;"]),
    ("Ljava/util/zip/GZIPInputStream;", &["Ljava/io/FilterInputStream;"]),
    ("Ljava/util/zip/ZipEntry;", &["Ljava/lang/Cloneable;"]),
    ("Ljava/util/zip/ZipException;", &["Ljava/io/IOException;"]),
    ("Ljava/util/zip/ZipInputStream;", &["Ljava/io/FilterInputStream;"]),
    ("Ljavax/crypto/AEADBadTagException;", &["Ljavax/crypto/BadPaddingException;"]),
    ("Ljavax/crypto/CipherInputStream;", &["Ljava/io/FilterInputStream;"]),
    ("Ljavax/crypto/Mac;", &["Ljava/lang/Cloneable;"]),
    ("Ljavax/crypto/SecretKey;", &["Ljava/security/Key;"]),
    ("Ljavax/crypto/ShortBufferException;", &["Ljava/security/GeneralSecurityException;"]),
    ("Ljavax/crypto/spec/IvParameterSpec;", &["Ljava/security/spec/AlgorithmParameterSpec;"]),
    ("Ljavax/crypto/spec/OAEPParameterSpec;", &["Ljava/security/spec/AlgorithmParameterSpec;"]),
    ("Ljavax/crypto/spec/PBEKeySpec;", &["Ljava/security/spec/KeySpec;"]),
    ("Ljavax/crypto/spec/PSource$PSpecified;", &["Ljavax/crypto/spec/PSource;"]),
    (
        "Ljavax/crypto/spec/SecretKeySpec;",
        &[
            "Ljava/security/spec/KeySpec;",
            "Ljavax/crypto/SecretKey;",
        ],
    ),
    ("Ljavax/net/ssl/SSLSocketFactory;", &["Ljavax/net/SocketFactory;"]),
    ("Lkotlin/NoWhenBranchMatchedException;", &["Ljava/lang/RuntimeException;"]),
    ("Lkotlin/NotImplementedError;", &["Ljava/lang/Error;"]),
    ("Lkotlin/Result$Failure;", &["Ljava/io/Serializable;"]),
    ("Lkotlin/Result;", &["Ljava/io/Serializable;"]),
    ("Lkotlin/Triple;", &["Ljava/io/Serializable;"]),
    ("Lkotlin/UByte;", &["Ljava/lang/Comparable;"]),
    (
        "Lkotlin/UByteArray;",
        &[
            "Ljava/util/Collection;",
            "Lkotlin/jvm/internal/markers/KMappedMarker;",
        ],
    ),
    ("Lkotlin/UInt;", &["Ljava/lang/Comparable;"]),
    (
        "Lkotlin/UIntArray;",
        &[
            "Ljava/util/Collection;",
            "Lkotlin/jvm/internal/markers/KMappedMarker;",
        ],
    ),
    ("Lkotlin/ULong;", &["Ljava/lang/Comparable;"]),
    (
        "Lkotlin/collections/ArrayDeque;",
        &[
            "Ljava/util/AbstractList;",
            "Lkotlin/jvm/internal/markers/KMutableList;",
        ],
    ),
    (
        "Lkotlin/collections/CharIterator;",
        &[
            "Ljava/util/Iterator;",
            "Lkotlin/jvm/internal/markers/KMappedMarker;",
        ],
    ),
    (
        "Lkotlin/collections/IntIterator;",
        &[
            "Ljava/util/Iterator;",
            "Lkotlin/jvm/internal/markers/KMappedMarker;",
        ],
    ),
    (
        "Lkotlin/collections/LongIterator;",
        &[
            "Ljava/util/Iterator;",
            "Lkotlin/jvm/internal/markers/KMappedMarker;",
        ],
    ),
    ("Lkotlin/collections/MapWithDefaultImpl;", &["Lkotlin/jvm/internal/markers/KMappedMarker;"]),
    ("Lkotlin/coroutines/jvm/internal/ContinuationImpl;", &["Ljava/io/Serializable;"]),
    (
        "Lkotlin/coroutines/jvm/internal/RestrictedSuspendLambda;",
        &[
            "Ljava/io/Serializable;",
            "Lkotlin/Function;",
            "Lkotlin/coroutines/jvm/internal/SuspendFunction;",
        ],
    ),
    (
        "Lkotlin/coroutines/jvm/internal/SuspendLambda;",
        &[
            "Ljava/io/Serializable;",
            "Lkotlin/Function;",
            "Lkotlin/coroutines/jvm/internal/SuspendFunction;",
        ],
    ),
    ("Lkotlin/enums/EnumEntries;", &["Lkotlin/jvm/internal/markers/KMappedMarker;"]),
    ("Lkotlin/jvm/functions/Function0;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function10;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function11;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function12;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function13;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function14;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function15;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function16;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function17;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function18;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function19;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function1;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function20;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function21;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function22;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function2;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function3;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function4;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function5;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function6;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function7;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function8;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/Function9;", &["Lkotlin/Function;"]),
    ("Lkotlin/jvm/functions/FunctionN;", &["Lkotlin/Function;"]),
    (
        "Lkotlin/jvm/internal/AdaptedFunctionReference;",
        &[
            "Ljava/io/Serializable;",
            "Lkotlin/Function;",
        ],
    ),
    (
        "Lkotlin/jvm/internal/FunctionReferenceImpl;",
        &[
            "Ljava/io/Serializable;",
            "Lkotlin/Function;",
        ],
    ),
    (
        "Lkotlin/jvm/internal/Lambda;",
        &[
            "Ljava/io/Serializable;",
            "Lkotlin/Function;",
        ],
    ),
    (
        "Lkotlin/jvm/internal/MutablePropertyReference1Impl;",
        &[
            "Ljava/io/Serializable;",
            "Lkotlin/jvm/functions/Function1;",
        ],
    ),
    (
        "Lkotlin/jvm/internal/PropertyReference0Impl;",
        &[
            "Ljava/io/Serializable;",
            "Lkotlin/jvm/functions/Function0;",
        ],
    ),
    (
        "Lkotlin/jvm/internal/PropertyReference1Impl;",
        &[
            "Ljava/io/Serializable;",
            "Lkotlin/jvm/functions/Function1;",
        ],
    ),
    ("Lkotlin/jvm/internal/Ref$BooleanRef;", &["Ljava/io/Serializable;"]),
    ("Lkotlin/jvm/internal/Ref$ByteRef;", &["Ljava/io/Serializable;"]),
    ("Lkotlin/jvm/internal/Ref$CharRef;", &["Ljava/io/Serializable;"]),
    ("Lkotlin/jvm/internal/Ref$DoubleRef;", &["Ljava/io/Serializable;"]),
    ("Lkotlin/jvm/internal/Ref$FloatRef;", &["Ljava/io/Serializable;"]),
    ("Lkotlin/jvm/internal/Ref$IntRef;", &["Ljava/io/Serializable;"]),
    ("Lkotlin/jvm/internal/Ref$LongRef;", &["Ljava/io/Serializable;"]),
    ("Lkotlin/jvm/internal/Ref$ObjectRef;", &["Ljava/io/Serializable;"]),
    ("Lkotlin/jvm/internal/Ref$ShortRef;", &["Ljava/io/Serializable;"]),
    ("Lkotlin/jvm/internal/markers/KMutableList;", &["Lkotlin/jvm/internal/markers/KMappedMarker;"]),
    ("Lkotlin/random/Random$Default;", &["Ljava/io/Serializable;"]),
    (
        "Lkotlin/ranges/CharRange;",
        &[
            "Ljava/lang/Iterable;",
            "Lkotlin/jvm/internal/markers/KMappedMarker;",
        ],
    ),
    (
        "Lkotlin/ranges/IntProgression;",
        &[
            "Ljava/lang/Iterable;",
            "Lkotlin/jvm/internal/markers/KMappedMarker;",
        ],
    ),
    (
        "Lkotlin/ranges/IntRange;",
        &[
            "Ljava/lang/Iterable;",
            "Lkotlin/jvm/internal/markers/KMappedMarker;",
        ],
    ),
    (
        "Lkotlin/ranges/LongRange;",
        &[
            "Ljava/lang/Iterable;",
            "Lkotlin/jvm/internal/markers/KMappedMarker;",
        ],
    ),
    ("Lkotlin/reflect/KFunction;", &["Lkotlin/Function;"]),
    ("Lkotlin/text/MatchGroupCollection;", &["Lkotlin/jvm/internal/markers/KMappedMarker;"]),
    ("Lkotlin/time/Duration;", &["Ljava/lang/Comparable;"]),
    ("Lkotlin/time/DurationUnit;", &["Ljava/lang/Enum;"]),
    (
        "Lkotlin/time/Instant;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
        ],
    ),
    ("Lkotlin/time/TimeSource$Monotonic$ValueTimeMark;", &["Ljava/lang/Comparable;"]),
    (
        "Lkotlin/uuid/Uuid;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
        ],
    ),
    ("Lkotlinx/coroutines/CancellableContinuationImpl;", &["Ljava/lang/Runnable;"]),
    ("Lkotlinx/coroutines/CompletableDeferred;", &["Lkotlinx/coroutines/Deferred;"]),
    ("Lkotlinx/coroutines/CompletableJob;", &["Lkotlinx/coroutines/Job;"]),
    ("Lkotlinx/coroutines/CoroutineStart;", &["Ljava/lang/Enum;"]),
    ("Lkotlinx/coroutines/Deferred;", &["Lkotlinx/coroutines/Job;"]),
    ("Lkotlinx/coroutines/Job;", &["Lkotlin/coroutines/CoroutineContext;"]),
    ("Lkotlinx/coroutines/MainCoroutineDispatcher;", &["Lkotlinx/coroutines/CoroutineDispatcher;"]),
    ("Lkotlinx/coroutines/channels/BufferOverflow;", &["Ljava/lang/Enum;"]),
    ("Lkotlinx/serialization/SerialName;", &["Ljava/lang/annotation/Annotation;"]),
    ("Lkotlinx/serialization/UnknownFieldException;", &["Lkotlinx/serialization/SerializationException;"]),
    ("Lkotlinx/serialization/internal/EnumDescriptor;", &["Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;"]),
    ("Lkotlinx/serialization/internal/InlineClassDescriptor;", &["Lkotlinx/serialization/internal/PluginGeneratedSerialDescriptor;"]),
    ("Lkotlinx/serialization/internal/IntArraySerializer;", &["Lkotlinx/serialization/internal/AbstractCollectionSerializer;"]),
    ("Lkotlinx/serialization/internal/LinkedHashMapSerializer;", &["Lkotlinx/serialization/internal/AbstractCollectionSerializer;"]),
    ("Lkotlinx/serialization/internal/LinkedHashSetSerializer;", &["Lkotlinx/serialization/internal/AbstractCollectionSerializer;"]),
    ("Lkotlinx/serialization/internal/ReferenceArraySerializer;", &["Lkotlinx/serialization/internal/AbstractCollectionSerializer;"]),
    ("Lkotlinx/serialization/json/JsonArray;", &["Lkotlin/jvm/internal/markers/KMappedMarker;"]),
    ("Lkotlinx/serialization/json/JsonArraySerializer;", &["Lkotlinx/serialization/KSerializer;"]),
    ("Lkotlinx/serialization/json/JsonClassDiscriminator;", &["Ljava/lang/annotation/Annotation;"]),
    ("Lkotlinx/serialization/json/JsonDecoder;", &["Lkotlinx/serialization/encoding/CompositeDecoder;"]),
    ("Lkotlinx/serialization/json/JsonElementSerializer;", &["Lkotlinx/serialization/KSerializer;"]),
    ("Lkotlinx/serialization/json/JsonNames;", &["Ljava/lang/annotation/Annotation;"]),
    ("Lkotlinx/serialization/json/JsonObject;", &["Lkotlin/jvm/internal/markers/KMappedMarker;"]),
    ("Lkotlinx/serialization/json/JsonObjectSerializer;", &["Lkotlinx/serialization/KSerializer;"]),
    ("Lkotlinx/serialization/json/JsonPrimitiveSerializer;", &["Lkotlinx/serialization/KSerializer;"]),
    ("Lkotlinx/serialization/json/internal/StreamingJsonDecoder;", &["Lkotlinx/serialization/encoding/AbstractDecoder;"]),
    ("Lkotlinx/serialization/json/internal/StreamingJsonEncoder;", &["Lkotlinx/serialization/encoding/AbstractEncoder;"]),
    (
        "Lokhttp3/Cache;",
        &[
            "Ljava/io/Closeable;",
            "Ljava/io/Flushable;",
        ],
    ),
    ("Lokhttp3/Call;", &["Ljava/lang/Cloneable;"]),
    ("Lokhttp3/Gzip;", &["Lokhttp3/CompressionInterceptor$DecompressionAlgorithm;"]),
    (
        "Lokhttp3/Headers;",
        &[
            "Ljava/lang/Iterable;",
            "Lkotlin/jvm/internal/markers/KMappedMarker;",
        ],
    ),
    ("Lokhttp3/Protocol;", &["Ljava/lang/Enum;"]),
    ("Lokhttp3/Response;", &["Ljava/lang/AutoCloseable;"]),
    ("Lokhttp3/ResponseBody;", &["Ljava/io/Closeable;"]),
    ("Lokio/Buffer$UnsafeCursor;", &["Ljava/lang/AutoCloseable;"]),
    (
        "Lokio/Buffer;",
        &[
            "Ljava/lang/Cloneable;",
            "Lokio/BufferedSink;",
        ],
    ),
    ("Lokio/BufferedSink;", &["Lokio/Sink;"]),
    ("Lokio/BufferedSource;", &["Ljava/lang/AutoCloseable;"]),
    (
        "Lokio/ByteString;",
        &[
            "Ljava/io/Serializable;",
            "Ljava/lang/Comparable;",
        ],
    ),
    ("Lokio/CipherSource;", &["Ljava/lang/AutoCloseable;"]),
    ("Lokio/ForwardingSource;", &["Lokio/Source;"]),
    ("Lokio/GzipSource;", &["Lokio/Source;"]),
    ("Lokio/InflaterSource;", &["Lokio/Source;"]),
    (
        "Lokio/Sink;",
        &[
            "Ljava/io/Closeable;",
            "Ljava/io/Flushable;",
        ],
    ),
    ("Lokio/Source;", &["Ljava/lang/AutoCloseable;"]),
    (
        "Lorg/jsoup/nodes/Attribute;",
        &[
            "Ljava/lang/Cloneable;",
            "Ljava/util/Map$Entry;",
        ],
    ),
    (
        "Lorg/jsoup/nodes/Attributes;",
        &[
            "Ljava/lang/Cloneable;",
            "Ljava/lang/Iterable;",
        ],
    ),
    (
        "Lorg/jsoup/nodes/Document;",
        &[
            "Ljava/lang/Cloneable;",
            "Ljava/lang/Iterable;",
        ],
    ),
    (
        "Lorg/jsoup/nodes/Element;",
        &[
            "Ljava/lang/Cloneable;",
            "Ljava/lang/Iterable;",
        ],
    ),
    ("Lorg/jsoup/nodes/Node;", &["Ljava/lang/Cloneable;"]),
    ("Lorg/jsoup/nodes/TextNode;", &["Ljava/lang/Cloneable;"]),
    ("Lorg/jsoup/parser/Parser;", &["Ljava/lang/Cloneable;"]),
    ("Lorg/jsoup/parser/Tag;", &["Ljava/lang/Cloneable;"]),
    ("Lorg/jsoup/select/Elements;", &["Ljava/util/ArrayList;"]),
    ("Lorg/jsoup/select/Evaluator$Class;", &["Lorg/jsoup/select/Evaluator;"]),
    ("Lorg/jsoup/select/Evaluator$Id;", &["Lorg/jsoup/select/Evaluator;"]),
    ("Lorg/jsoup/select/Evaluator$Tag;", &["Lorg/jsoup/select/Evaluator;"]),
    ("Lorg/jsoup/select/QueryParser;", &["Ljava/lang/AutoCloseable;"]),
];

pub(crate) fn of(class: &str) -> &'static [&'static str] {
    match SUPERTYPES.binary_search_by_key(&class, |(name, _)| name) {
        Ok(index) => SUPERTYPES[index].1,
        Err(_) => &[],
    }
}

/// Whether `class` is only known as somebody's supertype.
pub(crate) fn is_named(class: &str) -> bool {
    SUPERTYPES
        .iter()
        .any(|(_, supertypes)| supertypes.contains(&class))
}

#[cfg(test)]
mod tests {
    use super::SUPERTYPES;

    #[test]
    fn is_sorted_and_free_of_cycles() {
        assert!(SUPERTYPES.windows(2).all(|pair| pair[0].0 < pair[1].0));
        let mut vm = crate::vm::Vm::new(Vec::new(), Box::new(Vec::new())).unwrap();
        for (class, supertypes) in SUPERTYPES {
            // Some are only listed as somebody's supertype.
            let Ok(class) = vm.ensure_class_by_desc(class) else {
                continue;
            };
            for supertype in *supertypes {
                let supertype = vm.ensure_class_by_desc(supertype).unwrap();
                assert!(vm.is_assignable(class, supertype).unwrap());
            }
        }
    }
}
