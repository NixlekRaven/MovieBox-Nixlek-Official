package com.nixlek.moviebox.android

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent { MovieBoxMobileApp() }
    }
}

@Composable
private fun MovieBoxMobileApp() {
    var selected by remember { mutableIntStateOf(0) }
    val tabs = listOf("Home", "Search", "Library", "Settings")
    MaterialTheme {
        Scaffold(
            bottomBar = {
                NavigationBar {
                    tabs.forEachIndexed { index, label ->
                        NavigationBarItem(
                            selected = selected == index,
                            onClick = { selected = index },
                            icon = { Text(listOf("⌂", "⌕", "▣", "⚙")[index]) },
                            label = { Text(label) }
                        )
                    }
                }
            }
        ) { padding ->
            Surface(Modifier.fillMaxSize()) {
                Column(
                    modifier = Modifier.padding(padding).padding(horizontal = 24.dp, vertical = 20.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    Text("MOVIEBOX", style = MaterialTheme.typography.headlineMedium)
                    Text(tabs[selected], style = MaterialTheme.typography.titleLarge)
                    Text("Your movies, series, anime and live TV — together.")
                    Text("Native Android foundation · Initial development build")
                }
            }
        }
    }
}
