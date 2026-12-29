package com.nixlek.moviebox.core.model

enum class MediaKind { MOVIE, SERIES, LIVE_TV }

data class MediaItem(
    val id: String,
    val title: String,
    val posterUrl: String? = null,
    val kind: MediaKind,
    val description: String? = null,
    val year: Int? = null
)

data class Episode(
    val id: String,
    val title: String,
    val seasonNumber: Int,
    val episodeNumber: Int
)

data class PlaybackSource(
    val id: String,
    val label: String,
    val url: String,
    val headers: Map<String, String> = emptyMap()
)
