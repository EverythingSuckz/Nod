# The push connector's encryption library names these, but Nod never reaches the code that uses them.
-dontwarn com.google.api.client.http.**
-dontwarn com.google.errorprone.annotations.**
-dontwarn org.joda.time.**

# The code reader creates these by name. Its own rule keeps the classes but not their constructors.
-keepclassmembers class * implements com.google.firebase.components.ComponentRegistrar {
    <init>();
}
