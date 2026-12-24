package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.renderer

import io.paritytech.polkadotapp.feature_products_api.model.JsButtonVariant
import io.paritytech.polkadotapp.feature_products_api.model.JsColor
import io.paritytech.polkadotapp.feature_products_api.model.JsHorizontalAlignment
import io.paritytech.polkadotapp.feature_products_api.model.JsModifier
import io.paritytech.polkadotapp.feature_products_api.model.JsShape
import io.paritytech.polkadotapp.feature_products_api.model.JsTypographyStyle
import io.paritytech.polkadotapp.feature_products_api.model.JsWidget
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.Background
import uniffi.truapi.BorderStyle
import uniffi.truapi.ButtonProps
import uniffi.truapi.ButtonVariant
import uniffi.truapi.ColorToken
import uniffi.truapi.ColumnProps
import uniffi.truapi.Dimensions
import uniffi.truapi.DragAxis
import uniffi.truapi.HorizontalAlignment
import uniffi.truapi.MaterialsProps
import uniffi.truapi.Modifier
import uniffi.truapi.RendererNode
import uniffi.truapi.Shape
import uniffi.truapi.TextProps
import uniffi.truapi.TouchProps
import uniffi.truapi.TypographyStyle

class RendererNodeMappingTest {
    @Test
    fun `text keeps its own size when it names a style between headline large and title medium`() {
        val expected = mapOf(
            TypographyStyle.HEADLINE_MEDIUM to JsTypographyStyle.HEADLINE_MEDIUM,
            TypographyStyle.HEADLINE_SMALL to JsTypographyStyle.HEADLINE_SMALL,
            TypographyStyle.TITLE_EXTRA_LARGE to JsTypographyStyle.TITLE_EXTRA_LARGE,
            TypographyStyle.TITLE_LARGE to JsTypographyStyle.TITLE_LARGE,
        )

        val mapped = expected.keys.associateWith { style ->
            val node = RendererNode.Text(
                modifiers = emptyList(),
                props = TextProps(style = style, color = null),
                children = listOf(RendererNode.String("Score")),
            )
            (node.toJsWidget() as JsWidget.Text).style
        }

        assertEquals(expected, mapped)
    }

    @Test
    fun `a streamed tree maps like a decoded preview, so both faces draw alike`() {
        val node = RendererNode.Column(
            modifiers = listOf(
                Modifier.Padding(Dimensions(top = 12u, end = 8u, bottom = null, start = 4u)),
                Modifier.Background(Background(ColorToken.BG_SURFACE_NESTED, Shape.Circle)),
                Modifier.FillWidth(true),
                Modifier.FillHeight(false),
                Modifier.Width(40u),
                Modifier.MinHeight(10u),
            ),
            props = ColumnProps(horizontalAlignment = HorizontalAlignment.CENTER, verticalArrangement = null),
            children = listOf(
                RendererNode.Nil,
                RendererNode.Text(
                    modifiers = emptyList(),
                    props = TextProps(style = null, color = ColorToken.FG_WARNING),
                    children = listOf(RendererNode.String("Votes: "), RendererNode.String("1")),
                ),
                RendererNode.Button(
                    modifiers = emptyList(),
                    props = ButtonProps(text = "Vote", variant = ButtonVariant.SECONDARY, enabled = null, loading = true, clickAction = "vote"),
                    children = emptyList(),
                ),
            ),
        )

        val widget = node.toJsWidget() as JsWidget.Column

        assertEquals(JsHorizontalAlignment.CENTER, widget.horizontalAlignment)
        assertEquals(
            listOf(
                JsModifier.Padding(top = 12, end = 8, bottom = 12, start = 4),
                JsModifier.Background(JsColor.BG_SURFACE_NESTED, JsShape.Circle),
                JsModifier.FillMaxWidth(),
                JsModifier.Size(width = 40, height = null, minWidth = null, minHeight = 10),
            ),
            widget.modifiers,
        )
        assertEquals(2, widget.children.size)

        val text = widget.children[0] as JsWidget.Text
        assertEquals("Votes: 1", text.text)
        assertEquals(JsColor.FG_WARNING, text.color)

        val button = widget.children[1] as JsWidget.Button
        assertEquals(JsButtonVariant.SECONDARY, button.variant)
        assertEquals("absent enabled defaults to true", true, button.enabled)
        assertEquals(true, button.loading)
        assertEquals("vote", button.onClick)
    }

    // The core carries a size as an unsigned 64-bit number and Compose draws in Int dp, so a bare
    // conversion turns 4294967295 into -1 and Modifier.padding throws while the card composes. A
    // product must not be able to take the Pocket tab down with a number.
    @Test
    fun `a size no screen could hold is clamped rather than wrapped into a negative one`() {
        val node = RendererNode.Spacer(
            modifiers = listOf(
                Modifier.Padding(Dimensions(top = 4294967295u, end = 0u, bottom = null, start = null)),
                Modifier.Width(ULong.MAX_VALUE),
                Modifier.Border(BorderStyle(width = ULong.MAX_VALUE, color = ColorToken.FG_PRIMARY, shape = null)),
            ),
        )

        val modifiers = (node.toJsWidget() as JsWidget.Spacer).modifiers

        val padding = modifiers.filterIsInstance<JsModifier.Padding>().single()
        assertTrue("padding stayed drawable", listOfNotNull(padding.top, padding.end, padding.bottom, padding.start).all { it >= 0 })
        assertTrue("width stayed drawable", modifiers.filterIsInstance<JsModifier.Size>().single().width!! >= 0)
        assertTrue("border stayed drawable", modifiers.filterIsInstance<JsModifier.Border>().single().width >= 0)
    }

    @Test
    fun `a size within reach is carried through unchanged`() {
        val node = RendererNode.Spacer(modifiers = listOf(Modifier.Width(40u), Modifier.MinHeight(10u)))

        val size = (node.toJsWidget() as JsWidget.Spacer).modifiers.filterIsInstance<JsModifier.Size>().single()

        assertEquals(40, size.width)
        assertEquals(10, size.minHeight)
    }

    // The core settles materials by node number, so a node numbered differently here draws another
    // node's layers. The core counts depth first, parents before children, including nodes inside a Text.
    @Test
    fun `materials nodes take the numbers the core gives them`() {
        fun materials(vararg children: RendererNode) = RendererNode.Materials(MaterialsProps(emptyList(), 0uL), children.toList())
        val tree = RendererNode.Column(
            modifiers = emptyList(),
            props = ColumnProps(horizontalAlignment = null, verticalArrangement = null),
            children = listOf(
                materials(materials(RendererNode.Spacer(emptyList()))),
                RendererNode.Text(emptyList(), TextProps(style = null, color = null), listOf(RendererNode.String("a"), materials())),
                materials(RendererNode.Spacer(emptyList())),
            ),
        )

        assertEquals(
            JsWidget.Column(
                children = listOf(
                    JsWidget.Materials(0, listOf(JsWidget.Materials(1, listOf(JsWidget.Spacer())))),
                    JsWidget.Text(text = "a"),
                    JsWidget.Materials(3, listOf(JsWidget.Spacer())),
                ),
            ),
            tree.toJsWidget(),
        )
        assertTrue(tree.hasMaterials())
    }

    @Test
    fun `a touch node draws its children as a box and keeps the numbers of the materials inside it`() {
        fun materials() = RendererNode.Materials(MaterialsProps(emptyList(), 0uL), emptyList())
        val touch = RendererNode.Touch(TouchProps(DragAxis.ANY, null, emptyList(), null), listOf(materials()))
        val tree = RendererNode.Column(
            modifiers = emptyList(),
            props = ColumnProps(horizontalAlignment = null, verticalArrangement = null),
            children = listOf(materials(), touch, materials()),
        )

        assertEquals(
            JsWidget.Column(
                children = listOf(
                    JsWidget.Materials(0, emptyList()),
                    JsWidget.Box(children = listOf(JsWidget.Materials(1, emptyList()))),
                    JsWidget.Materials(2, emptyList()),
                ),
            ),
            tree.toJsWidget(),
        )
        assertTrue(touch.hasMaterials())
    }
}
