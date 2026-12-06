package net.joker1007.bookwall.feature.reader

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.GridView
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.SemanticsPropertyReceiver
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import android.app.Activity
import android.view.WindowManager
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import coil3.ImageLoader
import coil3.compose.AsyncImage
import coil3.compose.AsyncImagePainter
import kotlinx.coroutines.delay
import net.joker1007.bookwall.data.reader.PageSource
import net.joker1007.bookwall.data.reader.ReadingDirection
import net.joker1007.bookwall.data.reader.SpreadMode
import net.joker1007.bookwall.data.reader.TapAction
import net.joker1007.bookwall.data.reader.TapZone
import net.joker1007.bookwall.data.reader.TapZoneConfig
import net.joker1007.bookwall.data.reader.buildSpreads
import net.joker1007.bookwall.data.reader.flippedForRtl
import net.joker1007.bookwall.data.reader.isForward
import net.joker1007.bookwall.data.reader.slotIndexForPage
import net.joker1007.bookwall.data.reader.tapTargetPage
import net.joker1007.bookwall.ui.NextBookDialog
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.BiasAlignment
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import net.joker1007.bookwall.data.reader.FitMode
import net.joker1007.bookwall.data.reader.buildHalfSlots
import net.joker1007.bookwall.data.reader.halfTapTargetSlot
import androidx.compose.runtime.mutableStateMapOf
import net.joker1007.bookwall.data.reader.HalfPart

private const val ZOOM_EPS = 0.01f
private const val MAX_ZOOM_SCALE = 4f

/** Exposes the current page's zoom factor to tests via semantics. */
val ReaderZoomScaleKey = SemanticsPropertyKey<Float>("ReaderZoomScale")
private var SemanticsPropertyReceiver.readerZoomScale by ReaderZoomScaleKey

/** Exposes a height-fitted page's horizontal position (-1 = left edge, 1 = right edge) to tests. */
val ReaderPanBiasKey = SemanticsPropertyKey<Float>("ReaderPanBias")
private var SemanticsPropertyReceiver.readerPanBias by ReaderPanBiasKey

/**
 * Pinch-zoom state for the image reader. Held once at the [ReaderScreen] level
 * (not per pager slot) so it survives around the currently visible page and is
 * reset on every page change. Pan is clamped so a magnified page can't be
 * dragged past its own edges, assuming the default center [graphicsLayer] origin.
 */
@Stable
class ReaderZoomState {
    var scale by mutableFloatStateOf(1f)
        private set
    var offset by mutableStateOf(Offset.Zero)
        private set

    val isZoomed: Boolean get() = scale > 1f + ZOOM_EPS

    fun onTransform(pan: Offset, zoom: Float, containerSize: IntSize) {
        val newScale = (scale * zoom).coerceIn(1f, MAX_ZOOM_SCALE)
        val maxX = (containerSize.width * (newScale - 1f) / 2f).coerceAtLeast(0f)
        val maxY = (containerSize.height * (newScale - 1f) / 2f).coerceAtLeast(0f)
        val moved = offset + pan
        scale = newScale
        offset = if (newScale <= 1f + ZOOM_EPS) {
            Offset.Zero
        } else {
            Offset(moved.x.coerceIn(-maxX, maxX), moved.y.coerceIn(-maxY, maxY))
        }
    }

    fun reset() {
        scale = 1f
        offset = Offset.Zero
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ReaderScreen(
    onBack: () -> Unit,
    viewModel: ReaderViewModel = hiltViewModel(),
) {
    val state by viewModel.state.collectAsState()
    val imageLoader by viewModel.imageLoader.collectAsState()
    val tapConfig by viewModel.tapZoneConfig.collectAsState()
    val configuration = LocalConfiguration.current
    val isLandscape = configuration.screenWidthDp > configuration.screenHeightDp

    ImmersiveReaderEffect(menuVisible = state.menuVisible)

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black)
            .testTag(ReaderTags.ROOT),
    ) {
        when {
            state.loading -> CircularProgressIndicator(
                modifier = Modifier
                    .align(Alignment.Center)
                    .testTag(ReaderTags.LOADING),
            )
            state.error != null -> Text(
                text = state.error!!,
                color = Color.White,
                modifier = Modifier
                    .align(Alignment.Center)
                    .testTag(ReaderTags.ERROR),
            )
            state.pageCount == 0 -> Text(
                text = "表示できるページがありません",
                color = Color.White,
                modifier = Modifier.align(Alignment.Center),
            )
            else -> {
                val spreadEnabled = state.spreadMode.isEnabled(landscape = isLandscape)
                val fitMode = state.fitMode.effective(spreadEnabled)
                val halfEnabled = fitMode == FitMode.HALF
                // Whether each page is landscape, learned as its image loads.
                val landscapePages = remember { mutableStateMapOf<Int, Boolean>() }
                val halfSlots by remember(state.pageCount, halfEnabled) {
                    derivedStateOf {
                        if (halfEnabled) {
                            // Portrait pages are not split.
                            buildHalfSlots(state.pageCount, landscapePages.filterValues { !it }.keys)
                        } else {
                            emptyList()
                        }
                    }
                }
                val wideSingle = spreadEnabled && state.wideSingle
                val spreadSlots by remember(state.pageCount, spreadEnabled, state.pageOffset, wideSingle) {
                    derivedStateOf {
                        val wide = if (wideSingle) landscapePages.filterValues { it }.keys else emptySet()
                        buildSpreads(state.pageCount, spreadEnabled, state.pageOffset, wide)
                    }
                }
                val slots = if (halfEnabled) halfSlots.map { listOf(it.page) } else spreadSlots

                key(spreadEnabled, state.pageOffset, halfEnabled) {
                    val scope = rememberCoroutineScope()
                    val pagerState = rememberPagerState(
                        initialPage = slotIndexForPage(slots, state.currentPage),
                        pageCount = { slots.size },
                    )
                    val zoom = remember { ReaderZoomState() }
                    // Only flips the pager's scroll gate when zoom crosses the
                    // threshold, so a pinch doesn't recompose the pager per frame.
                    val zoomed by remember { derivedStateOf { zoom.isZoomed } }

                    LaunchedEffect(state.currentPage, slots) {
                        // A page can span two slots (half mode), so compare pages, not slot indices.
                        val shown = slots.getOrNull(pagerState.currentPage).orEmpty()
                        if (state.currentPage !in shown && !pagerState.isScrollInProgress) {
                            zoom.reset()
                            pagerState.animateScrollToPage(slotIndexForPage(slots, state.currentPage))
                        }
                    }
                    // Report only once the scroll has settled: a long programmatic jump
                    // passes through intermediate pages, and reporting those would
                    // restart the effect above and cut the jump short.
                    LaunchedEffect(pagerState, slots) {
                        snapshotFlow { pagerState.currentPage to pagerState.isScrollInProgress }
                            .collect { (slot, scrolling) ->
                                zoom.reset()
                                if (!scrolling) {
                                    slots.getOrNull(slot)?.firstOrNull()?.let(viewModel::onPageSettled)
                                }
                            }
                    }

                    val lastPage = (state.pageCount - 1).coerceAtLeast(0)
                    val dispatchTap: (TapZone) -> Unit = { zone ->
                        val effectiveZone =
                            if (state.direction == ReadingDirection.RTL) zone.flippedForRtl() else zone
                        val action = tapConfig.actionFor(effectiveZone)
                        when {
                            action == TapAction.TOGGLE_MENU -> viewModel.toggleMenu()
                            // Halves are slots of the same page, so step the pager itself.
                            halfEnabled ->
                                if (action.isForward() && pagerState.currentPage >= slots.lastIndex && state.nextBook != null) {
                                    viewModel.requestNextBookConfirm()
                                } else {
                                    halfTapTargetSlot(action, pagerState.currentPage, halfSlots)?.let { target ->
                                        scope.launch {
                                            zoom.reset()
                                            pagerState.animateScrollToPage(target)
                                        }
                                    }
                                }
                            // Tapping forward on the last page offers the next queued book.
                            action.isForward() && state.currentPage >= lastPage && state.nextBook != null ->
                                viewModel.requestNextBookConfirm()
                            else -> tapTargetPage(action, slots, state.currentPage)?.let(viewModel::goToPage)
                        }
                    }

                    HorizontalPager(
                        state = pagerState,
                        reverseLayout = state.direction == ReadingDirection.RTL,
                        beyondViewportPageCount = 1,
                        userScrollEnabled = !zoomed,
                        // Keyed so the view stays put when slots are regrouped as page
                        // orientations become known.
                        key = { index ->
                            if (halfEnabled) {
                                halfSlots.getOrNull(index)?.let { "${it.page}:${it.part}" } ?: index
                            } else {
                                slots.getOrNull(index)?.firstOrNull() ?: index
                            }
                        },
                        modifier = Modifier
                            .fillMaxSize()
                            .testTag(ReaderTags.PAGER),
                    ) { slotIndex ->
                        SpreadSlot(
                            pages = slots[slotIndex],
                            direction = state.direction,
                            fitMode = fitMode,
                            halfPart = halfSlots.getOrNull(slotIndex)?.part ?: HalfPart.WHOLE,
                            onPageOrientation = { page, landscape ->
                                if (landscapePages[page] != landscape) landscapePages[page] = landscape
                            },
                            pageSource = viewModel.pageSource,
                            imageLoader = imageLoader,
                            onTapZone = dispatchTap,
                            zoom = zoom,
                            zoomEnabled = slotIndex == pagerState.currentPage,
                        )
                    }
                }

                if (state.menuVisible) {
                    TopAppBar(
                        title = { Text(state.title, color = Color.White) },
                        navigationIcon = {
                            IconButton(onClick = onBack) {
                                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "戻る", tint = Color.White)
                            }
                        },
                        actions = {
                            IconButton(
                                onClick = viewModel::openThumbnails,
                                modifier = Modifier.testTag(ReaderTags.THUMBNAILS_BUTTON),
                            ) {
                                Icon(Icons.Default.GridView, contentDescription = "サムネイル一覧", tint = Color.White)
                            }
                            IconButton(
                                onClick = viewModel::openSettings,
                                modifier = Modifier.testTag(ReaderTags.SETTINGS_BUTTON),
                            ) {
                                Icon(Icons.Default.Settings, contentDescription = "設定", tint = Color.White)
                            }
                        },
                        colors = TopAppBarDefaults.topAppBarColors(containerColor = Color.Black.copy(alpha = 0.6f)),
                        modifier = Modifier.align(Alignment.TopCenter),
                    )

                    PageScrubber(
                        currentPage = state.currentPage,
                        pageCount = state.pageCount,
                        pageSource = viewModel.pageSource,
                        imageLoader = imageLoader,
                        onScrub = viewModel::goToPage,
                        modifier = Modifier.align(Alignment.BottomCenter),
                    )
                }

                if (state.thumbnailsVisible) {
                    ReaderThumbnailGrid(
                        currentPage = state.currentPage,
                        pageCount = state.pageCount,
                        pageSource = viewModel.pageSource,
                        imageLoader = imageLoader,
                        onSelect = viewModel::selectThumbnail,
                        onClose = viewModel::closeThumbnails,
                    )
                }
            }
        }
    }

    if (state.settingsVisible) {
        ReaderSettingsSheet(
            direction = state.direction,
            spreadMode = state.spreadMode,
            spreadEnabled = state.spreadMode.isEnabled(landscape = isLandscape),
            fitMode = state.fitMode,
            wideSingle = state.wideSingle,
            tapConfig = tapConfig,
            onDirectionChange = viewModel::setDirection,
            onSpreadModeChange = viewModel::setSpreadMode,
            onFitModeChange = viewModel::setFitMode,
            onWideSingleChange = viewModel::setWideSingle,
            onNudgeOffset = viewModel::nudgeOffset,
            onZoneAction = viewModel::setZoneAction,
            onDismiss = viewModel::closeSettings,
        )
    }

    state.nextBook?.let { next ->
        if (state.confirmNextVisible) {
            NextBookDialog(
                title = next.title,
                onConfirm = viewModel::confirmNextBook,
                onDismiss = viewModel::dismissNextBookConfirm,
            )
        }
    }
}

@Composable
private fun SpreadSlot(
    pages: List<Int>,
    direction: ReadingDirection,
    fitMode: FitMode,
    halfPart: HalfPart,
    onPageOrientation: (page: Int, landscape: Boolean) -> Unit,
    pageSource: PageSource?,
    imageLoader: ImageLoader?,
    onTapZone: (TapZone) -> Unit,
    zoom: ReaderZoomState,
    zoomEnabled: Boolean,
) {
    val ordered = if (direction == ReadingDirection.RTL) pages.reversed() else pages
    var containerSize by remember { mutableStateOf(IntSize.Zero) }
    Row(
        modifier = Modifier
            .fillMaxSize()
            .onSizeChanged { containerSize = it }
            .pointerInput(Unit) {
                detectTapGestures { offset ->
                    val third = size.width / 3f
                    val zone = when {
                        offset.x < third -> TapZone.LEFT
                        offset.x > size.width - third -> TapZone.RIGHT
                        else -> TapZone.CENTER
                    }
                    onTapZone(zone)
                }
            }
            // Only the visible page reacts to and renders the pinch transform;
            // prefetched neighbors (beyondViewportPageCount) stay at identity so
            // they don't inherit the shared zoom state.
            .then(
                if (zoomEnabled) {
                    Modifier
                        .testTag(ReaderTags.ZOOM_LAYER)
                        .semantics { readerZoomScale = zoom.scale }
                        // Pan/zoom is detected *before* graphicsLayer so pan deltas
                        // stay in raw screen pixels, matching the clamp math. Events
                        // are consumed only for a two-finger pinch or while already
                        // zoomed; a single finger at 1x is left for the pager to page.
                        .pointerInput(Unit) {
                            awaitEachGesture {
                                awaitFirstDown(requireUnconsumed = false)
                                do {
                                    val event = awaitPointerEvent()
                                    val multiTouch = event.changes.count { it.pressed } >= 2
                                    if (multiTouch || zoom.isZoomed) {
                                        zoom.onTransform(
                                            pan = event.calculatePan(),
                                            zoom = if (multiTouch) event.calculateZoom() else 1f,
                                            containerSize = containerSize,
                                        )
                                        event.changes.forEach {
                                            if (it.positionChanged()) it.consume()
                                        }
                                    }
                                } while (event.changes.any { it.pressed })
                            }
                        }
                        .graphicsLayer {
                            scaleX = zoom.scale
                            scaleY = zoom.scale
                            translationX = zoom.offset.x
                            translationY = zoom.offset.y
                        }
                } else {
                    Modifier
                }
            ),
    ) {
        ordered.forEachIndexed { index, page ->
            // In a two-page spread, hug the pages to the center so they join
            // like an open book (no gap); a lone page stays centered.
            val alignment = when {
                ordered.size < 2 -> Alignment.Center
                index == 0 -> Alignment.CenterEnd
                else -> Alignment.CenterStart
            }
            Box(modifier = Modifier.weight(1f).fillMaxHeight()) {
                imageLoader?.let { loader ->
                    var pageLoading by remember(page) { mutableStateOf(false) }
                    val model = pageSource?.pageModel(page)
                    val onLoading = { loading: Boolean -> pageLoading = loading }
                    when {
                        fitMode == FitMode.HALF && halfPart != HalfPart.WHOLE -> HalfPage(
                            page = page,
                            model = model,
                            imageLoader = loader,
                            // The half read first sits on the side reading starts from.
                            showRight = (halfPart == HalfPart.FIRST) == (direction == ReadingDirection.RTL),
                            onLoading = onLoading,
                            onOrientation = { landscape -> onPageOrientation(page, landscape) },
                        )
                        fitMode != FitMode.WIDTH -> HeightFitPage(page, model, loader, direction, zoom, onLoading)
                        else -> AsyncImage(
                            model = model,
                            contentDescription = null,
                            imageLoader = loader,
                            contentScale = ContentScale.Fit,
                            alignment = alignment,
                            onState = { state ->
                                onLoading(state is AsyncImagePainter.State.Loading)
                                state.aspectRatio()?.let { onPageOrientation(page, it > 1f) }
                            },
                            modifier = Modifier.fillMaxSize(),
                        )
                    }
                    PageLoadingIndicator(
                        loading = pageLoading,
                        modifier = Modifier.align(Alignment.Center),
                    )
                }
            }
        }
    }
}

private fun AsyncImagePainter.State.aspectRatio(): Float? {
    val size = (this as? AsyncImagePainter.State.Success)?.painter?.intrinsicSize ?: return null
    return if (size.isSpecified && size.height > 0f) size.width / size.height else null
}

/**
 * A page scaled to the full height. When that makes it wider than the screen,
 * a one-finger drag pans it; once it reaches an edge the drag is left to the
 * pager, so the next swipe turns the page.
 */
@Composable
private fun HeightFitPage(
    page: Int,
    model: Any?,
    imageLoader: ImageLoader,
    direction: ReadingDirection,
    zoom: ReaderZoomState,
    onLoading: (Boolean) -> Unit,
) {
    // -1 shows the left edge, 1 the right edge; start on the side reading begins.
    var bias by remember(page, direction) {
        mutableFloatStateOf(if (direction == ReadingDirection.RTL) 1f else -1f)
    }
    var aspect by remember(page) { mutableFloatStateOf(0f) }
    var container by remember { mutableStateOf(IntSize.Zero) }
    val overflow = (container.height * aspect - container.width).coerceAtLeast(0f)

    AsyncImage(
        model = model,
        contentDescription = null,
        imageLoader = imageLoader,
        contentScale = ContentScale.FillHeight,
        alignment = if (overflow > 0f) BiasAlignment(bias, 0f) else Alignment.Center,
        onState = { state ->
            onLoading(state is AsyncImagePainter.State.Loading)
            state.aspectRatio()?.let { aspect = it }
        },
        modifier = Modifier
            .fillMaxSize()
            .onSizeChanged { container = it }
            .testTag(ReaderTags.heightFitTag(page))
            .semantics { readerPanBias = bias }
            .pointerInput(overflow) {
                if (overflow <= 0f) return@pointerInput
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    var travelled = 0f
                    var panning = false
                    var passive = false
                    do {
                        val event = awaitPointerEvent()
                        // Pinches and drags on a magnified page belong to the zoom layer.
                        if (event.changes.count { it.pressed } >= 2 || zoom.isZoomed) passive = true
                        val change = event.changes.firstOrNull { it.id == down.id }
                        if (!passive && change != null) {
                            val dx = change.positionChange().x
                            if (!panning) {
                                travelled += dx
                                panning = abs(travelled) > viewConfiguration.touchSlop
                            }
                            if (panning && dx != 0f) {
                                val moved = (bias - 2f * dx / overflow).coerceIn(-1f, 1f)
                                if (moved != bias) {
                                    bias = moved
                                    change.consume()
                                } else {
                                    passive = true
                                }
                            }
                        }
                    } while (event.changes.any { it.pressed })
                }
            },
    )
}

/**
 * One half of a landscape page, fitted to the screen. The image is laid out on
 * a canvas twice the screen width, so the requested half fits the screen and is
 * decoded at that resolution; the other half is clipped away. Nothing is drawn
 * until the page is known to be landscape.
 */
@Composable
private fun HalfPage(
    page: Int,
    model: Any?,
    imageLoader: ImageLoader,
    showRight: Boolean,
    onLoading: (Boolean) -> Unit,
    onOrientation: (landscape: Boolean) -> Unit,
) {
    var aspect by remember(page) { mutableFloatStateOf(0f) }
    AsyncImage(
        model = model,
        contentDescription = null,
        imageLoader = imageLoader,
        contentScale = ContentScale.Fit,
        onState = { state ->
            onLoading(state is AsyncImagePainter.State.Loading)
            state.aspectRatio()?.let {
                aspect = it
                onOrientation(it > 1f)
            }
        },
        modifier = Modifier
            .fillMaxSize()
            .testTag(ReaderTags.halfTag(page, showRight))
            .graphicsLayer { alpha = if (aspect > 1f) 1f else 0f }
            .clipToBounds()
            .layout { measurable, constraints ->
                val width = constraints.maxWidth
                val height = constraints.maxHeight
                val placeable = measurable.measure(Constraints.fixed(width * 2, height))
                // The split line sits on a screen edge; when the half is narrower
                // than the screen, shift it so the half is centered.
                val halfWidth = if (aspect > 0f) minOf(width.toFloat(), height * aspect / 2f) else width.toFloat()
                val slack = ((width - halfWidth) / 2f).roundToInt()
                layout(width, height) {
                    placeable.place(if (showRight) -width + slack else -slack, 0)
                }
            },
    )
}

/**
 * Spinner shown while a page image is still being prepared server-side.
 * Appears only after a short grace period so cached pages don't flash it.
 */
@Composable
private fun PageLoadingIndicator(loading: Boolean, modifier: Modifier = Modifier) {
    val visible by produceState(false, loading) {
        if (loading) {
            delay(PAGE_LOADING_GRACE_MS)
            value = true
        } else {
            value = false
        }
    }
    if (visible) {
        CircularProgressIndicator(modifier = modifier.testTag(ReaderTags.PAGE_LOADING))
    }
}

private const val PAGE_LOADING_GRACE_MS = 200L

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ReaderSettingsSheet(
    direction: ReadingDirection,
    spreadMode: SpreadMode,
    spreadEnabled: Boolean,
    fitMode: FitMode,
    wideSingle: Boolean,
    tapConfig: TapZoneConfig,
    onDirectionChange: (ReadingDirection) -> Unit,
    onSpreadModeChange: (SpreadMode) -> Unit,
    onFitModeChange: (FitMode) -> Unit,
    onWideSingleChange: (Boolean) -> Unit,
    onNudgeOffset: () -> Unit,
    onZoneAction: (TapZone, TapAction) -> Unit,
    onDismiss: () -> Unit,
) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 24.dp)
                .padding(bottom = 32.dp)
                .verticalScroll(rememberScrollState())
                .testTag(ReaderTags.SETTINGS_SHEET),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text("リーダー設定", style = MaterialTheme.typography.titleMedium)

            SettingSwitchRow(
                label = "右から左に読む (RTL)",
                checked = direction == ReadingDirection.RTL,
                onCheckedChange = { onDirectionChange(if (it) ReadingDirection.RTL else ReadingDirection.LTR) },
                testTag = ReaderTags.DIRECTION_SWITCH,
            )
            Text("見開き表示", style = MaterialTheme.typography.bodyLarge)
            SingleChoiceSegmentedButtonRow(modifier = Modifier.fillMaxWidth()) {
                SpreadMode.entries.forEachIndexed { index, mode ->
                    SegmentedButton(
                        selected = mode == spreadMode,
                        onClick = { onSpreadModeChange(mode) },
                        shape = SegmentedButtonDefaults.itemShape(index = index, count = SpreadMode.entries.size),
                        modifier = Modifier.testTag(ReaderTags.spreadModeTag(mode)),
                    ) {
                        Text(spreadModeLabel(mode))
                    }
                }
            }
            if (spreadMode == SpreadMode.AUTO) {
                Text(
                    "横向きのときだけ見開きで表示します。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (spreadMode != SpreadMode.OFF) {
                SettingSwitchRow(
                    label = "横長のページは 1 枚で表示",
                    checked = wideSingle,
                    onCheckedChange = onWideSingleChange,
                    testTag = ReaderTags.WIDE_SINGLE_SWITCH,
                )
            }
            if (spreadEnabled) {
                OutlinedButton(
                    onClick = onNudgeOffset,
                    modifier = Modifier.testTag(ReaderTags.OFFSET_BUTTON),
                ) {
                    Text("ページを1つずらす")
                }
            }

            Text("ページの合わせ方", style = MaterialTheme.typography.bodyLarge)
            SingleChoiceSegmentedButtonRow(modifier = Modifier.fillMaxWidth()) {
                FitMode.entries.forEachIndexed { index, mode ->
                    SegmentedButton(
                        selected = mode == fitMode,
                        onClick = { onFitModeChange(mode) },
                        shape = SegmentedButtonDefaults.itemShape(index = index, count = FitMode.entries.size),
                        modifier = Modifier.testTag(ReaderTags.fitModeTag(mode)),
                    ) {
                        Text(fitModeLabel(mode))
                    }
                }
            }
            fitModeDescription(fitMode, spreadEnabled)?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }

            Text("タップ操作", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 8.dp))
            Text(
                "中央タップはメニュー表示で固定。右から左に読む設定では左右が反転します。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            TapZoneRow("左", tapConfig.left, { onZoneAction(TapZone.LEFT, it) }, ReaderTags.TAP_LEFT)
            TapZoneRow("右", tapConfig.right, { onZoneAction(TapZone.RIGHT, it) }, ReaderTags.TAP_RIGHT)
        }
    }
}

@Composable
private fun TapZoneRow(
    zoneLabel: String,
    action: TapAction,
    onSelect: (TapAction) -> Unit,
    testTag: String,
) {
    var expanded by remember { mutableStateOf(false) }
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(zoneLabel, style = MaterialTheme.typography.bodyLarge)
        Box {
            TextButton(onClick = { expanded = true }, modifier = Modifier.testTag(testTag)) {
                Text(tapActionLabel(action))
            }
            DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
                TapAction.entries.forEach { option ->
                    DropdownMenuItem(
                        text = { Text(tapActionLabel(option)) },
                        onClick = {
                            onSelect(option)
                            expanded = false
                        },
                    )
                }
            }
        }
    }
}

private fun spreadModeLabel(mode: SpreadMode): String = when (mode) {
    SpreadMode.OFF -> "オフ"
    SpreadMode.AUTO -> "自動"
    SpreadMode.ON -> "オン"
}

private fun fitModeLabel(mode: FitMode): String = when (mode) {
    FitMode.WIDTH -> "横幅"
    FitMode.HEIGHT -> "縦幅"
    FitMode.HALF -> "ハーフ"
}

private fun fitModeDescription(mode: FitMode, spreadEnabled: Boolean): String? = when {
    mode == FitMode.WIDTH -> null
    spreadEnabled -> "見開き表示中は横幅に合わせて表示します。"
    mode == FitMode.HEIGHT -> "縦いっぱいに表示します。はみ出した左右はスワイプで動かせます。"
    else -> "横長のページを左右に分け、半分ずつ 1 ページとして送ります。縦長のページは縦幅に合わせて表示します。"
}

private fun tapActionLabel(action: TapAction): String = when (action) {
    TapAction.NONE -> "なし"
    TapAction.TOGGLE_MENU -> "メニュー"
    TapAction.PREVIOUS -> "前へ"
    TapAction.NEXT -> "次へ"
    TapAction.PREVIOUS_SINGLE -> "前へ(単ページ)"
    TapAction.NEXT_SINGLE -> "次へ(単ページ)"
    TapAction.PREVIOUS_CONTINUOUS -> "前へ(連続)"
    TapAction.NEXT_CONTINUOUS -> "次へ(連続)"
}

@Composable
private fun SettingSwitchRow(
    label: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    testTag: String,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge)
        Switch(checked = checked, onCheckedChange = onCheckedChange, modifier = Modifier.testTag(testTag))
    }
}

@Composable
private fun PageScrubber(
    currentPage: Int,
    pageCount: Int,
    pageSource: PageSource?,
    imageLoader: ImageLoader?,
    onScrub: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    var dragging by remember { mutableStateOf<Int?>(null) }
    val shown = dragging ?: currentPage

    Column(
        modifier = modifier.fillMaxWidth(),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        if (dragging != null && imageLoader != null) {
            Surface(
                color = Color.Black.copy(alpha = 0.8f),
                modifier = Modifier
                    .padding(bottom = 4.dp)
                    .testTag(ReaderTags.SCRUB_THUMBNAIL),
            ) {
                Column(
                    modifier = Modifier.padding(8.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    AsyncImage(
                        model = pageSource?.pageModel(shown),
                        contentDescription = null,
                        imageLoader = imageLoader,
                        contentScale = ContentScale.Fit,
                        modifier = Modifier.size(width = 100.dp, height = 140.dp),
                    )
                    Text("${shown + 1}", color = Color.White, style = MaterialTheme.typography.labelSmall)
                }
            }
        }

        Surface(color = Color.Black.copy(alpha = 0.6f), modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier
                    .windowInsetsPadding(WindowInsets.navigationBars)
                    .padding(horizontal = 16.dp, vertical = 8.dp),
            ) {
                Text(
                    text = "${shown + 1} / $pageCount",
                    color = Color.White,
                    style = MaterialTheme.typography.labelMedium,
                    modifier = Modifier.align(Alignment.CenterHorizontally),
                )
                Slider(
                    value = shown.toFloat(),
                    onValueChange = { dragging = it.toInt() },
                    onValueChangeFinished = {
                        dragging?.let(onScrub)
                        dragging = null
                    },
                    valueRange = 0f..(pageCount - 1).coerceAtLeast(1).toFloat(),
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag(ReaderTags.SCRUBBER),
                )
            }
        }
    }
}

/**
 * While the reader is shown, hides the system bars for immersive reading
 * (shown again when the menu is open) and lets page images extend into the
 * display cutout. Restores the defaults when leaving the reader.
 */
@Composable
private fun ImmersiveReaderEffect(menuVisible: Boolean) {
    val view = LocalView.current
    if (view.isInEditMode) return
    val window = (view.context as Activity).window
    val controller = remember(window, view) { WindowCompat.getInsetsController(window, view) }

    DisposableEffect(Unit) {
        val originalCutoutMode = window.attributes.layoutInDisplayCutoutMode
        val originalLightStatus = controller.isAppearanceLightStatusBars
        val originalLightNav = controller.isAppearanceLightNavigationBars
        window.attributes = window.attributes.apply {
            layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }
        controller.systemBarsBehavior =
            WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        // The reader background is black, so use light (white) system bar icons.
        controller.isAppearanceLightStatusBars = false
        controller.isAppearanceLightNavigationBars = false
        onDispose {
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode = originalCutoutMode
            }
            controller.isAppearanceLightStatusBars = originalLightStatus
            controller.isAppearanceLightNavigationBars = originalLightNav
            controller.show(WindowInsetsCompat.Type.systemBars())
        }
    }

    // Run after composition commits; toggling the controller during composition
    // can be overridden by the window's own inset pass and never take effect.
    LaunchedEffect(menuVisible) {
        if (menuVisible) {
            controller.show(WindowInsetsCompat.Type.systemBars())
        } else {
            controller.hide(WindowInsetsCompat.Type.systemBars())
        }
    }
}

object ReaderTags {
    const val ROOT = "reader_root"
    const val PAGER = "reader_pager"
    const val ZOOM_LAYER = "reader_zoom_layer"
    const val LOADING = "reader_loading"
    const val PAGE_LOADING = "reader_page_loading"
    const val ERROR = "reader_error"
    const val SETTINGS_BUTTON = "reader_settings_button"
    const val SETTINGS_SHEET = "reader_settings_sheet"
    const val THUMBNAILS_BUTTON = "reader_thumbnails_button"
    const val THUMBNAIL_GRID = "reader_thumbnail_grid"
    const val THUMBNAIL_LIST = "reader_thumbnail_list"
    const val THUMBNAIL_CLOSE = "reader_thumbnail_close"
    const val DIRECTION_SWITCH = "reader_direction_switch"
    const val SPREAD_MODE_ROW = "reader_spread_mode"
    const val OFFSET_BUTTON = "reader_offset_button"
    const val WIDE_SINGLE_SWITCH = "reader_wide_single_switch"
    const val SCRUBBER = "reader_scrubber"
    const val SCRUB_THUMBNAIL = "reader_scrub_thumbnail"
    const val TAP_LEFT = "reader_tap_left"
    const val TAP_RIGHT = "reader_tap_right"

    fun spreadModeTag(mode: SpreadMode): String = "${SPREAD_MODE_ROW}_${mode.name.lowercase()}"

    fun fitModeTag(mode: FitMode): String = "reader_fit_mode_${mode.name.lowercase()}"

    fun heightFitTag(page: Int): String = "reader_height_fit_$page"

    fun halfTag(page: Int, right: Boolean): String = "reader_half_${page}_${if (right) "right" else "left"}"

    fun thumbnailTag(page: Int): String = "reader_thumbnail_$page"
}
