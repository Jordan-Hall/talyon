# The toolchain the apps build with, on the server: JDK 17, the Android SDK
# (platforms 35 and 37.0, build-tools 35.0.0 and 37.0.0, NDKs 26.3 and 27.2,
# as the Gradle build asks for them; the native engine builds with NDK 26.3),
# Node 22 with pnpm 11 (unused since the React Native app was removed on
# 12 Nov 2026; left in place so the cached Rust layer below is not rebuilt on
# the shared server) and Rust with the Android target and cargo-ndk. The source, the signing key and the output
# folder are mounted when it runs (deploy/android/build_on_server.sh).
FROM eclipse-temurin:17-jdk-jammy

RUN apt-get update && apt-get install -y --no-install-recommends \
        curl unzip git build-essential python3 ca-certificates \
    && rm -rf /var/lib/apt/lists/*

ENV ANDROID_HOME=/opt/android-sdk
ENV PATH=$PATH:$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools
RUN mkdir -p $ANDROID_HOME/cmdline-tools \
    && curl -fsSL -o /tmp/tools.zip https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip \
    && unzip -q /tmp/tools.zip -d $ANDROID_HOME/cmdline-tools \
    && mv $ANDROID_HOME/cmdline-tools/cmdline-tools $ANDROID_HOME/cmdline-tools/latest \
    && rm /tmp/tools.zip \
    && yes | sdkmanager --licenses >/dev/null \
    && sdkmanager --install "platform-tools" "platforms;android-35" "build-tools;35.0.0" "ndk;26.3.11579264" >/dev/null \
    && sdkmanager --install "platforms;android-37.0" "build-tools;37.0.0" "ndk;27.2.12479018" "cmake;3.22.1" >/dev/null

# Node and pnpm: were for the React Native app (removed). Drop this layer the
# next time the toolchain is rebuilt from scratch anyway.
RUN curl -fsSL https://deb.nodesource.com/setup_22.x | bash - \
    && apt-get install -y --no-install-recommends nodejs \
    && rm -rf /var/lib/apt/lists/* \
    && npm install -g pnpm@11.25.0 >/dev/null

ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
ENV PATH=$PATH:/opt/cargo/bin
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable \
    && rustup target add aarch64-linux-android \
    && cargo install cargo-ndk --locked

# zstd makes the delta patches build.sh publishes beside each APK. Its own
# layer after the cached ones above, so adding it rebuilds nothing else.
RUN apt-get update && apt-get install -y --no-install-recommends zstd \
    && rm -rf /var/lib/apt/lists/*

COPY build.sh /usr/local/bin/gd-android-build
RUN chmod +x /usr/local/bin/gd-android-build
WORKDIR /src/android
ENTRYPOINT ["gd-android-build"]
