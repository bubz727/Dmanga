package app.cash.quickjs

/**
 * Desktop shim for `app.cash.quickjs.QuickJsException` thrown when JavaScript evaluation fails.
 */
class QuickJsException @JvmOverloads constructor(
    message: String?,
    val jsStackTrace: String? = null,
) : RuntimeException(message)
