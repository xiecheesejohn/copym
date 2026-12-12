package io.github.xiecheesejohn.copym

/**
 * Bindings to the Rust core (`crates/copym-android`). Errors are thrown as
 * [RuntimeException]; structured results are JSON strings (see [Model.kt]).
 * [join] blocks for up to ~10 s, everything else is fast.
 */
object Native {
    init {
        System.loadLibrary("copym_android")
    }

    /** `qingjianLan`: the Qingjian link listens on the LAN, not only on loopback;
     *  `qingjianSend`: copym's items go to Qingjian too. */
    @JvmStatic external fun open(dataDir: String, deviceName: String, peers: String, qingjianLan: Boolean, qingjianSend: Boolean)
    @JvmStatic external fun version(): Long
    @JvmStatic external fun list(query: String, regex: Boolean, filter: Int, limit: Int): String
    @JvmStatic external fun text(id: Long): String?
    @JvmStatic external fun image(id: Long): ByteArray?
    @JvmStatic external fun thumb(id: Long): ByteArray?
    @JvmStatic external fun addText(text: String, source: String?): Boolean
    @JvmStatic external fun addImage(png: ByteArray, source: String?): Boolean
    @JvmStatic external fun touch(id: Long)
    @JvmStatic external fun delete(id: Long)
    @JvmStatic external fun togglePin(id: Long)
    /** Note typed by the user (empty = remove); searched like the text, synced to paired devices. */
    @JvmStatic external fun setNote(id: Long, note: String)
    /** Replace the text of an item (keeps its place, pin and note); throws on failure. */
    @JvmStatic external fun editText(id: Long, text: String)
    /** Snippet fields as JSON `[[name, default], …]`; null = not a snippet. */
    @JvmStatic external fun templateFields(text: String): String?
    /** Fill in a snippet: `inputs` is a JSON object, `tzOffset` seconds east of UTC. */
    @JvmStatic external fun templateExpand(text: String, inputs: String, tzOffset: Long, clipboard: String): String
    @JvmStatic external fun clear()
    @JvmStatic external fun syncStatus(): String
    @JvmStatic external fun pairStart(): String
    @JvmStatic external fun join(code: String): String
    @JvmStatic external fun leave()

    // the Qingjian input method on this phone (it reads the clipboard in the background and pushes to copym)
    /** `{port, pairing: idle|pairing|paired|failed, pairedName, lastReceived, received, peers: [{id, name, address, status, lastSeen}]}` */
    @JvmStatic external fun qingjianStatus(): String
    /** Pair with the 6-digit code Qingjian shows (`code@ip:port` for another address); the result shows in [qingjianStatus]. */
    @JvmStatic external fun qingjianPair(code: String)
    @JvmStatic external fun qingjianUnpair(id: String)
    @JvmStatic external fun qingjianSync()
    /** Restart the Qingjian link, open to the LAN or loopback only. */
    @JvmStatic external fun qingjianSetLan(lan: Boolean)
    /** Offer copym's items to Qingjian or not (restarts the link). */
    @JvmStatic external fun qingjianSetSend(send: Boolean)
    /** A code for another Qingjian device to enter (LAN mode); valid for 2 minutes. */
    @JvmStatic external fun qingjianBeginPairing(): String
    @JvmStatic external fun qingjianCancelPairing()
    /** NsdManager found a Qingjian device (`address` = ip:port). */
    @JvmStatic external fun qingjianFound(id: String, name: String, model: String, address: String)
    @JvmStatic external fun qingjianGone(id: String)

    // groups (same model and groups.toml format as the desktop app)
    @JvmStatic external fun groups(): String
    @JvmStatic external fun setGroups(json: String)
    @JvmStatic external fun listGroup(query: String, regex: Boolean, group: Int, limit: Int): String
    @JvmStatic external fun groupCounts(query: String, regex: Boolean): String
    /** Items an unsaved draft group would contain; -1 = invalid rule. */
    @JvmStatic external fun draftCount(groupsJson: String, index: Int): Int
    /** Full content prepared for the preview (type, text, pretty JSON, color values). */
    @JvmStatic external fun detail(id: Long): String
}
