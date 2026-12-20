// Launcher de aplicativos - Quickshell
// Abre/fecha: qs -c launcher ipc call launcher toggle
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Widgets
import QtQuick
import "Colors.js" as C

PanelWindow {
    id: root

    // A janela fica sempre mapeada: alternar `visible` neste compositor
    // tem atraso de 2-4s. Escondida = altura 0 (não captura cliques).
    visible: true
    property bool shown: false

    color: "transparent"

    anchors {
        top: true
    }
    margins.top: 38

    implicitWidth: 420
    implicitHeight: shown ? 380 : 0
    exclusiveZone: 0
    focusable: true

    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: shown ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None
    WlrLayershell.namespace: "launcher"

    readonly property color cBg: C.bgAlpha
    readonly property color cFg: C.onSurface
    readonly property color cDim: C.outline
    readonly property color cAccent: C.primary
    readonly property string fontName: "JetBrainsMono Nerd Font"

    // O popup "Config reloaded" só pode ser inibido de dentro do handler de
    // reloadCompleted (o flag é limpo antes da checagem em cada reload).
    Connections {
        target: Quickshell
        function onReloadCompleted() { Quickshell.inhibitReloadPopup() }
    }

    property string query: ""
    property int selected: 0

    // binding reativo: reavalia quando query muda e quando o modelo
    // de aplicativos termina de carregar (população é assíncrona)
    property var filtered: {
        const q = root.query.toLowerCase().trim()
        let list = DesktopEntries.applications.values.filter(e => !e.noDisplay)
        if (q !== "")
            list = list.filter(e => (e.name + " " + (e.keywords || "") + " " + (e.genericName || "")).toLowerCase().includes(q))
        list.sort((a, b) => a.name.localeCompare(b.name))
        return list
    }

    onFilteredChanged: root.selected = 0

    function launch(i) {
        const e = root.filtered[i]
        if (!e)
            return
        e.execute()
        root.shown = false
    }

    function open() {
        root.query = ""
        search.text = ""
        root.shown = true
        search.forceActiveFocus()
    }

    IpcHandler {
        target: "launcher"
        function reload(): void { Quickshell.reload(true) }
        function toggle(): void { root.shown ? root.shown = false : root.open() }
        function show(): void { root.open() }
        function hide(): void { root.shown = false }
    }

    onShownChanged: if (shown) search.forceActiveFocus()

    Rectangle {
        anchors.fill: parent
        visible: root.shown
        radius: 14
        color: root.cBg
        border.width: 1
        border.color: C.borderFg

        Column {
            anchors {
                fill: parent
                margins: 14
            }
            spacing: 10

            TextInput {
                id: search
                width: parent.width
                font.family: root.fontName
                font.pixelSize: 14
                color: root.cFg
                selectionColor: root.cAccent
                clip: true
                onTextChanged: root.query = text
                Keys.onPressed: (e) => {
                    if (e.key === Qt.Key_Escape) {
                        root.shown = false
                        e.accepted = true
                    } else if (e.key === Qt.Key_Return || e.key === Qt.Key_Enter) {
                        root.launch(root.selected)
                        e.accepted = true
                    } else if (e.key === Qt.Key_Down) {
                        root.selected = Math.min(root.selected + 1, root.filtered.length - 1)
                        e.accepted = true
                    } else if (e.key === Qt.Key_Up) {
                        root.selected = Math.max(root.selected - 1, 0)
                        e.accepted = true
                    }
                }
                Text {
                    anchors.fill: parent
                    visible: search.text === ""
                    text: "Buscar aplicativo…"
                    color: root.cDim
                    font: parent.font
                }
            }

            Rectangle {
                width: parent.width
                height: 1
                color: C.borderFg
            }

            ListView {
                id: list
                width: parent.width
                height: parent.height - 45
                clip: true
                model: root.filtered

                delegate: Rectangle {
                    required property var modelData
                    required property int index

                    width: list.width
                    height: 34
                    radius: 8
                    color: index === root.selected ? C.hoverFg : "transparent"

                    Row {
                        anchors {
                            left: parent.left
                            leftMargin: 8
                            verticalCenter: parent.verticalCenter
                        }
                        spacing: 8

                        IconImage {
                            anchors.verticalCenter: parent.verticalCenter
                            implicitSize: 16
                            source: Quickshell.iconPath(modelData.icon)
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: modelData.name
                            color: root.cFg
                            font.family: root.fontName
                            font.pixelSize: 12
                        }
                    }

                    MouseArea {
                        anchors.fill: parent
                        hoverEnabled: true
                        onEntered: root.selected = index
                        onClicked: root.launch(index)
                    }
                }
            }
        }
    }
}
