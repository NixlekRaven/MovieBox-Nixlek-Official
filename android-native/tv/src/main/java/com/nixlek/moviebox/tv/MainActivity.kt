package com.nixlek.moviebox.tv

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent { MovieBoxTvApp() }
    }
}

@Composable
private fun MovieBoxTvApp() {
    var selected by remember { mutableIntStateOf(0) }
    val sections = listOf("Home", "Movies", "Series", "Anime", "Live TV", "Library", "Settings")
    MaterialTheme {
        Surface(Modifier.fillMaxSize(), color = Color(0xFF0B0B12)) {
            Row(Modifier.fillMaxSize().padding(48.dp), horizontalArrangement = Arrangement.spacedBy(40.dp)) {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.width(190.dp)) {
                    Text("MOVIEBOX", color = Color.White, style = MaterialTheme.typography.headlineSmall)
                    sections.forEachIndexed { index, section ->
                        var focused by remember { mutableStateOf(false) }
                        Surface(
                            modifier = Modifier.onFocusChanged { focused = it.isFocused }.focusable().clickable { selected = index },
                            color = if (selected == index || focused) Color(0xFF7548D8) else Color.Transparent,
                            shape = RoundedCornerShape(12.dp),
                            border = if (focused) BorderStroke(2.dp, Color.White) else null
                        ) {
                            Text(section, color = Color.White, modifier = Modifier.padding(horizontal = 18.dp, vertical = 12.dp))
                        }
                    }
                }
                Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
                    Text("Welcome to MovieBox", color = Color.White, style = MaterialTheme.typography.headlineLarge)
                    Text("Discover movies, series, anime and live television.", color = Color(0xFFB8B8C8))
                    Row(horizontalArrangement = Arrangement.spacedBy(18.dp)) {
                        listOf("Featured", "Continue Watching", "Popular").forEach { title ->
                            Surface(
                                modifier = Modifier.width(220.dp).focusable(),
                                color = Color(0xFF1B1B28),
                                shape = RoundedCornerShape(16.dp),
                                border = BorderStroke(1.dp, Color(0xFF353548))
                            ) {
                                Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Text(title, color = Color.White, style = MaterialTheme.typography.titleMedium)
                                    Text("Content catalogue will connect in the next stage.", color = Color(0xFFB8B8C8))
                                }
                            }
                        }
                    }
                    Text("Google TV native foundation · Initial development build", color = Color(0xFF77778A))
                }
            }
        }
    }
}
