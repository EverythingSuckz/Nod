package rocks.wrench.nod

fun interface Clock {
    fun now(): Long
}

fun Clock.seconds(): Long = now() / 1000
