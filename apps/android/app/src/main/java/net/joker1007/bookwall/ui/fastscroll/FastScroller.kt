package net.joker1007.bookwall.ui.fastscroll

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

object FastScrollTags {
    const val THUMB = "fast_scroll_thumb"
    const val LABEL = "fast_scroll_label"
}

private val ThumbTouchWidth = 40.dp
private val ThumbHeight = 56.dp
private const val HIDE_DELAY_MILLIS = 1_500L

/** Overlay for the end edge of a grid; [label] names the position of an item index. */
@Composable
fun FastScroller(state: LazyGridState, modifier: Modifier = Modifier, label: (Int) -> String? = { null }) {
    FastScroller(
        snapshot = { state.fastScrollSnapshot() },
        isScrollInProgress = { state.isScrollInProgress },
        onScrollTo = { state.requestScrollToItem(it.index, it.offsetPx) },
        label = { label(state.firstVisibleItemIndex) },
        modifier = modifier,
    )
}

@Composable
fun FastScroller(state: LazyListState, modifier: Modifier = Modifier, label: (Int) -> String? = { null }) {
    FastScroller(
        snapshot = { state.fastScrollSnapshot() },
        isScrollInProgress = { state.isScrollInProgress },
        onScrollTo = { state.requestScrollToItem(it.index, it.offsetPx) },
        label = { label(state.firstVisibleItemIndex) },
        modifier = modifier,
    )
}

/**
 * A thumb that appears while the list scrolls and can be dragged to jump
 * anywhere in it. Only the thumb takes touches, and only while it is shown.
 */
@Composable
private fun FastScroller(
    snapshot: () -> FastScrollSnapshot?,
    isScrollInProgress: () -> Boolean,
    onScrollTo: (FastScrollTarget) -> Unit,
    label: () -> String?,
    modifier: Modifier = Modifier,
) {
    val current by remember { derivedStateOf { snapshot()?.takeIf { it.canScroll } } }
    val scrolling by remember { derivedStateOf(isScrollInProgress) }
    var dragging by remember { mutableStateOf(false) }
    var dragFraction by remember { mutableFloatStateOf(0f) }
    var shown by remember { mutableStateOf(false) }
    var trackPx by remember { mutableIntStateOf(0) }
    val thumbPx = with(LocalDensity.current) { ThumbHeight.roundToPx() }

    LaunchedEffect(scrolling, dragging) {
        if (scrolling || dragging) {
            shown = true
        } else {
            delay(HIDE_DELAY_MILLIS)
            shown = false
        }
    }

    val visible = shown && current != null
    val alpha by animateFloatAsState(if (visible) 1f else 0f, label = "fastScrollAlpha")
    val travelPx = (trackPx - thumbPx).coerceAtLeast(1)
    val draggableState = rememberDraggableState { delta ->
        dragFraction = (dragFraction + delta / travelPx).coerceIn(0f, 1f)
        current?.let { onScrollTo(it.target(dragFraction)) }
    }

    Box(modifier = modifier.fillMaxHeight().onSizeChanged { trackPx = it.height }) {
        if (!visible && alpha == 0f) return@Box
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .align(Alignment.TopEnd)
                .offset {
                    val fraction = if (dragging) dragFraction else current?.fraction ?: 0f
                    IntOffset(0, (fraction * travelPx).roundToInt())
                }
                .graphicsLayer { this.alpha = alpha },
        ) {
            val text = if (dragging) label() else null
            if (text != null) {
                Text(
                    text = text,
                    style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.onPrimary,
                    maxLines = 1,
                    modifier = Modifier
                        .testTag(FastScrollTags.LABEL)
                        .background(MaterialTheme.colorScheme.primary, RoundedCornerShape(50))
                        .padding(horizontal = 14.dp, vertical = 6.dp),
                )
            }
            Box(
                contentAlignment = Alignment.CenterEnd,
                modifier = Modifier
                    .width(ThumbTouchWidth)
                    .height(ThumbHeight)
                    .testTag(FastScrollTags.THUMB)
                    .systemGestureExclusion()
                    .draggable(
                        state = draggableState,
                        orientation = Orientation.Vertical,
                        enabled = visible,
                        startDragImmediately = true,
                        onDragStarted = {
                            dragFraction = current?.fraction ?: 0f
                            dragging = true
                        },
                        onDragStopped = { dragging = false },
                    ),
            ) {
                Box(
                    modifier = Modifier
                        .padding(end = 4.dp)
                        .width(if (dragging) 8.dp else 6.dp)
                        .fillMaxHeight()
                        .background(
                            if (dragging) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline,
                            CircleShape,
                        ),
                )
            }
        }
    }
}

private fun LazyGridState.fastScrollSnapshot(): FastScrollSnapshot? {
    val info = layoutInfo
    val rows = info.visibleItemsInfo.groupBy { it.row }.values
    val firstRow = rows.firstOrNull() ?: return null
    val itemsPerRow = rows.maxOf { it.size }
    val rowHeight = rows.map { row -> row.maxOf { it.size.height } }.average().toFloat()
    val first = firstRow.first()
    return FastScrollSnapshot(
        firstRow = first.index / itemsPerRow,
        firstRowScrolledPx = -first.offset.y,
        rowExtentPx = rowHeight + info.mainAxisItemSpacing,
        totalRows = FastScrollSnapshot.rowsFor(info.totalItemsCount, itemsPerRow),
        viewportPx = info.viewportEndOffset - info.viewportStartOffset,
        extraContentPx = info.beforeContentPadding + info.afterContentPadding - info.mainAxisItemSpacing,
        itemsPerRow = itemsPerRow,
    )
}

private fun LazyListState.fastScrollSnapshot(): FastScrollSnapshot? {
    val info = layoutInfo
    val first = info.visibleItemsInfo.firstOrNull() ?: return null
    val itemHeight = info.visibleItemsInfo.map { it.size }.average().toFloat()
    return FastScrollSnapshot(
        firstRow = first.index,
        firstRowScrolledPx = -first.offset,
        rowExtentPx = itemHeight + info.mainAxisItemSpacing,
        totalRows = info.totalItemsCount,
        viewportPx = info.viewportEndOffset - info.viewportStartOffset,
        extraContentPx = info.beforeContentPadding + info.afterContentPadding - info.mainAxisItemSpacing,
    )
}
