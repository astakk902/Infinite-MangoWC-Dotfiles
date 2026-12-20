// Painel de Controle - Quickshell
// Brilho, volume, Wi-Fi e Bluetooth, com submenus
// Abre/fecha: qs -c control-panel ipc call controlpanel toggle
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import "Colors.js" as C

ShellRoot {
    id: root

    property bool shown: false
    property string mode: "main" // main | wifi | bright | vol

    property int brightnessPct: 0
    property int volumePct: 0
    property bool volumeMuted: false
    property bool wifiOn: false
    property string wifiLabel: ""
    property bool btAvailable: false
    property bool btOn: false
    property string errorText: ""

    property var wifiNets: []
    property string selectedNet: ""
    property bool selectedSecured: false

    readonly property color cBg: C.bgAlpha // mesma transparência da barra
    readonly property color cFg: C.onSurface
    readonly property color cDim: C.outline
    readonly property color cAccent: C.primary
    readonly property color cGreen: C.tertiary
    readonly property color cRed: C.error
    readonly property color cTrack: C.surfaceContainer
    readonly property string fontName: "JetBrainsMono Nerd Font"

    // O popup "Config reloaded" só pode ser inibido de dentro do handler de
    // reloadCompleted (o flag é limpo antes da checagem em cada reload).
    Connections {
        target: Quickshell
        function onReloadCompleted() { Quickshell.inhibitReloadPopup() }
    }

    readonly property int panelW: 340
    readonly property int panelH: 400
    readonly property int miniH: 52
    readonly property int menuH: 380

    // ---------- processos ----------
    Process {
        id: pBrightGet
        command: ["brightnessctl", "-m"]
        stdout: StdioCollector {
            onStreamFinished: {
                const parts = text.trim().split(",")
                if (parts.length >= 4)
                    root.brightnessPct = parseInt(parts[3].replace("%", "")) || 0
            }
        }
    }

    Process {
        id: pBrightSet
        stderr: StdioCollector {
            onStreamFinished: {
                if (text.trim() !== "") {
                    root.errorText = "Brilho sem permissão. Configure a regra udev no NixOS."
                    pBrightGet.running = true
                } else {
                    root.errorText = ""
                }
            }
        }
    }

    Process {
        id: pVolGet
        command: ["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"]
        stdout: StdioCollector {
            onStreamFinished: {
                const m = text.match(/Volume:\s*([\d.]+)/)
                if (m)
                    root.volumePct = Math.round(parseFloat(m[1]) * 100)
                root.volumeMuted = text.includes("[MUTED]")
            }
        }
    }

    Process { id: pVolSet }

    Process {
        id: pWifiGet
        command: ["nmcli", "-t", "-f", "TYPE,STATE,CONNECTION", "device", "status"]
        stdout: StdioCollector {
            onStreamFinished: {
                root.wifiOn = false
                root.wifiLabel = "desligado"
                for (const line of text.trim().split("\n")) {
                    const p = line.split(":")
                    if (p[0] === "wifi") {
                        root.wifiOn = p[1] !== "unavailable"
                        root.wifiLabel = p[2] || (p[1] === "connected" ? "conectado" : p[1])
                        break
                    }
                }
            }
        }
    }

    Process {
        id: pWifiList
        stdout: StdioCollector {
            onStreamFinished: root.parseWifi(text)
        }
    }

    Process {
        id: pWifiConnect
        stdout: StdioCollector { onStreamFinished: root.errorText = "" }
        stderr: StdioCollector {
            onStreamFinished: {
                if (text.trim() !== "")
                    root.errorText = text.trim().split("\n").pop()
                pWifiGet.running = true
            }
        }
    }

    Process {
        id: pBtGet
        command: ["bluetoothctl", "show"]
        stdout: StdioCollector {
            onStreamFinished: {
                root.btAvailable = text.includes("Controller")
                root.btOn = text.includes("Powered: yes")
            }
        }
    }

    Process { id: pBtSet }

    Timer {
        interval: 2000
        repeat: true
        running: root.shown
        onTriggered: root.refresh()
    }

    Timer {
        id: wifiPoll
        interval: 8000
        repeat: true
        running: root.shown && root.mode === "wifi"
        onTriggered: root.scanWifi(false)
    }

    // ---------- funções ----------
    function refresh() {
        if (!pBrightGet.running) pBrightGet.running = true
        if (!pVolGet.running) pVolGet.running = true
        if (!pWifiGet.running) pWifiGet.running = true
        if (!pBtGet.running) pBtGet.running = true
    }

    function setBrightness(v) {
        root.brightnessPct = v
        if (pBrightSet.running) return
        pBrightSet.command = ["brightnessctl", "set", v + "%"]
        pBrightSet.running = true
    }

    function setVolume(v) {
        root.volumePct = v
        if (pVolSet.running) return
        pVolSet.command = ["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", (v / 100).toFixed(2)]
        pVolSet.running = true
    }

    function toggleMute() {
        if (pVolSet.running) return
        pVolSet.command = ["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]
        pVolSet.running = true
    }

    function toggleBt() {
        if (!root.btAvailable || pBtSet.running) return
        pBtSet.command = ["bluetoothctl", "power", root.btOn ? "off" : "on"]
        pBtSet.running = true
    }

    function scanWifi(rescan) {
        if (pWifiList.running) return
        pWifiList.command = ["nmcli", "-t", "-f", "IN-USE,SSID,SECURITY,SIGNAL", "dev", "wifi", "list"]
            .concat(rescan ? ["--rescan", "yes"] : [])
        pWifiList.running = true
    }

    function parseWifi(out) {
        const seen = {}
        for (const line of out.trim().split("\n")) {
            if (!line) continue
            // campos com ':' escapado como '\:' no SSID
            const parts = line.replace(/\\:/g, "\u0001").split(":")
            if (parts.length < 4) continue
            const signal = parseInt(parts[parts.length - 1]) || 0
            const security = parts[parts.length - 2].replace(/\u0001/g, ":")
            const ssid = parts.slice(1, parts.length - 2).join(":").replace(/\u0001/g, ":")
            if (!ssid) continue
            if (!seen[ssid] || seen[ssid].signal < signal)
                seen[ssid] = { ssid: ssid, security: security, signal: signal }
        }
        const arr = Object.values(seen)
        arr.sort((a, b) => b.signal - a.signal)
        root.wifiNets = arr
    }

    function openNet(net) {
        root.errorText = ""
        if (net.security === "" || net.security === "--") {
            root.selectedNet = ""
            root.connectNet(net.ssid, "")
        } else {
            root.selectedNet = net.ssid
            root.selectedSecured = true
            passInput.text = ""
            passInput.forceActiveFocus()
        }
    }

    function connectNet(ssid, pass) {
        if (pWifiConnect.running) return
        pWifiConnect.command = ["nmcli", "dev", "wifi", "connect", ssid].concat(pass ? ["password", pass] : [])
        pWifiConnect.running = true
    }

    function openMode(m) {
        root.errorText = ""
        root.mode = m
        if (m === "wifi") root.scanWifi(true)
    }

    function back() {
        root.mode = "main"
        root.selectedNet = ""
        root.errorText = ""
    }

    function openPanel() {
        root.shown = true
        root.refresh()
    }

    function closePanel() {
        root.shown = false
        root.back()
    }

    IpcHandler {
        target: "controlpanel"
        function reload(): void { Quickshell.reload(true) }
        function toggle(): void { root.shown ? root.closePanel() : root.openPanel() }
        function open(): void { root.openPanel() }
        function close(): void { root.closePanel() }
        function openMenu(m: string): void { root.openPanel(); root.openMode(m) }
        function state(): string { return JSON.stringify({ shown: root.shown, mode: root.mode, h: panel.implicitHeight, mh: menu.implicitHeight }) }
    }

    // ---------- componentes ----------
    component SectionLabel: Text {
        font.family: root.fontName
        font.pixelSize: 12
        color: root.cFg
    }

    component SliderBar: Item {
        id: slider
        property real value: 0
        signal moved(real v)

        height: 18

        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            height: 4
            radius: 2
            color: root.cTrack
        }
        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width * Math.min(slider.value, 100) / 100
            height: 4
            radius: 2
            color: root.cAccent
        }
        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            x: Math.max(0, Math.min(parent.width * Math.min(slider.value, 100) / 100 - 5, parent.width - 10))
            width: 10
            height: 10
            radius: 5
            color: root.cFg
        }
        MouseArea {
            anchors.fill: parent
            onPressed: (e) => slider.moved(Math.round(100 * e.x / slider.width))
            onPositionChanged: (e) => {
                if (pressed)
                    slider.moved(Math.round(100 * Math.max(0, Math.min(1, e.x / slider.width))))
            }
        }
    }

    component ToggleSwitch: Item {
        id: sw
        property bool checked: false
        signal toggled()

        implicitWidth: 34
        implicitHeight: 16

        Rectangle {
            anchors.fill: parent
            radius: 8
            color: sw.checked ? root.cGreen : root.cTrack
        }
        Rectangle {
            width: 12
            height: 12
            radius: 6
            y: 2
            x: sw.checked ? parent.width - 14 : 2
            color: root.cBg
            Behavior on x { NumberAnimation { duration: 120 } }
        }
        MouseArea {
            anchors.fill: parent
            onClicked: sw.toggled()
        }
    }

    // linha-botão dos menus
    component RowButton: Rectangle {
        id: btn
        property string icon: ""
        property string label: ""
        property string value: ""
        signal clicked()

        width: parent ? parent.width : 0
        height: 40
        radius: 10
        color: hover.containsMouse ? C.hoverFg : C.softFg

        Row {
            anchors {
                fill: parent
                leftMargin: 10
                rightMargin: 10
            }
            spacing: 8

            SectionLabel {
                anchors.verticalCenter: parent.verticalCenter
                text: btn.icon
            }
            SectionLabel {
                anchors.verticalCenter: parent.verticalCenter
                text: btn.label
            }
            Item {
                width: Math.max(0, btn.width - 140)
                height: 1
            }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                font.family: root.fontName
                font.pixelSize: 11
                color: root.cDim
                text: btn.value
            }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                font.family: root.fontName
                font.pixelSize: 12
                color: root.cDim
                text: "›"
            }
        }

        MouseArea {
            id: hover
            anchors.fill: parent
            hoverEnabled: true
            onClicked: btn.clicked()
        }
    }

    // ---------- janela principal ----------
    PanelWindow {
        id: panel

        // sempre mapeada (toggling por visible tem atraso neste compositor)
        visible: true
        color: "transparent"

        anchors {
            top: true
            right: true
        }
        margins {
            top: 38
            right: 10
        }

        implicitWidth: root.panelW
        implicitHeight: !root.shown ? 0 : root.mode === "main" ? root.panelH : root.miniH
        exclusiveZone: 0
        focusable: true

        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.OnDemand
        WlrLayershell.namespace: "control-panel"

        Rectangle {
            anchors.fill: parent
            // sem visible a borda de 1px "vaza" como uma linha mesmo com altura 0
            visible: root.shown
            radius: 14
            color: root.cBg
            border.width: 1
            border.color: C.borderFg

            Column {
                id: mainCol
                anchors {
                    top: parent.top
                    left: parent.left
                    right: parent.right
                    margins: 16
                }
                spacing: 12

                // cabeçalho
                Item {
                    width: parent.width
                    height: 16
                    SectionLabel {
                        anchors.left: parent.left
                        anchors.verticalCenter: parent.verticalCenter
                        text: "󰒓  Controle"
                        font.bold: true
                    }
                    Text {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        font.family: root.fontName
                        font.pixelSize: 12
                        color: root.cDim
                        text: "✕"
                        MouseArea {
                            anchors.fill: parent
                            anchors.margins: -6
                            onClicked: root.shown = false
                        }
                    }
                }

                // linhas principais (minimizadas quando um submenu abre)
                Column {
                    width: parent.width
                    spacing: 10
                    visible: root.mode === "main"

                    RowButton {
                        icon: root.wifiOn ? "󰤨" : "󰤭"
                        label: "Wi-Fi"
                        value: root.wifiLabel
                        onClicked: root.openMode("wifi")
                    }

                    RowButton {
                        icon: "☀"
                        label: "Brilho"
                        value: root.brightnessPct + "%"
                        onClicked: root.openMode("bright")
                    }

                    RowButton {
                        icon: root.volumeMuted ? "" : "󰕾"
                        label: "Volume"
                        value: root.volumeMuted ? "mudo" : root.volumePct + "%"
                        onClicked: root.openMode("vol")
                    }

                    // bluetooth (sem submenu)
                    Rectangle {
                        width: parent.width
                        height: 40
                        radius: 10
                        color: C.softFg

                        Row {
                            anchors {
                                fill: parent
                                leftMargin: 10
                                rightMargin: 10
                            }
                            spacing: 8

                            SectionLabel {
                                anchors.verticalCenter: parent.verticalCenter
                                text: ""
                                opacity: root.btAvailable ? 1 : 0.5
                            }
                            SectionLabel {
                                anchors.verticalCenter: parent.verticalCenter
                                text: "Bluetooth"
                                opacity: root.btAvailable ? 1 : 0.5
                            }
                            Item {
                                width: Math.max(0, parent.width - 160)
                                height: 1
                            }
                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                font.family: root.fontName
                                font.pixelSize: 11
                                color: root.cDim
                                text: root.btAvailable ? (root.btOn ? "ligado" : "desligado") : "sem adaptador"
                            }
                            ToggleSwitch {
                                anchors.verticalCenter: parent.verticalCenter
                                checked: root.btOn
                                opacity: root.btAvailable ? 1 : 0.4
                                onToggled: root.toggleBt()
                            }
                        }
                    }

                    Text {
                        width: parent.width
                        visible: root.errorText !== ""
                        wrapMode: Text.Wrap
                        font.family: root.fontName
                        font.pixelSize: 10
                        color: root.cRed
                        text: root.errorText
                    }
                }
            }
        }
    }

    // ---------- janela do submenu ----------
    PanelWindow {
        id: menu

        visible: true
        color: "transparent"

        anchors {
            top: true
            right: true
        }
        margins {
            top: 38 + root.miniH + 6
            right: 10
        }

        implicitWidth: root.panelW
        implicitHeight: root.shown && root.mode !== "main" ? root.menuH : 0
        exclusiveZone: 0
        focusable: true

        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.OnDemand
        WlrLayershell.namespace: "control-panel-menu"

        Rectangle {
            anchors.fill: parent
            visible: root.shown && root.mode !== "main"
            radius: 14
            color: root.cBg
            border.width: 1
            border.color: C.borderFg

            Column {
                anchors {
                    top: parent.top
                    left: parent.left
                    right: parent.right
                    margins: 16
                }
                spacing: 12

                // cabeçalho do submenu
                Item {
                    width: parent.width
                    height: 16
                    Row {
                        anchors.left: parent.left
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 8
                        Text {
                            font.family: root.fontName
                            font.pixelSize: 12
                            color: root.cDim
                            text: "‹"
                            MouseArea {
                                anchors.fill: parent
                                anchors.margins: -6
                                onClicked: root.back()
                            }
                        }
                        SectionLabel {
                            font.bold: true
                            text: root.mode === "wifi" ? "Wi-Fi" : root.mode === "bright" ? "Brilho" : "Volume"
                        }
                    }
                    Text {
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        font.family: root.fontName
                        font.pixelSize: 12
                        color: root.cDim
                        text: "✕"
                        MouseArea {
                            anchors.fill: parent
                            anchors.margins: -6
                            onClicked: {
                                root.shown = false
                                root.back()
                            }
                        }
                    }
                }

                // ---- Wi-Fi ----
                Column {
                    width: parent.width
                    spacing: 8
                    visible: root.mode === "wifi"

                    Text {
                        font.family: root.fontName
                        font.pixelSize: 10
                        color: root.cDim
                        text: root.wifiOn ? "conectado: " + root.wifiLabel : "Wi-Fi desligado"
                    }

                    // senha da rede selecionada
                    Column {
                        width: parent.width
                        spacing: 6
                        visible: root.selectedNet !== ""

                        Text {
                            font.family: root.fontName
                            font.pixelSize: 10
                            color: root.cFg
                            text: "Senha de " + root.selectedNet
                        }

                        TextInput {
                            id: passInput
                            width: parent.width
                            font.family: root.fontName
                            font.pixelSize: 12
                            color: root.cFg
                            echoMode: TextInput.Password
                            clip: true

                            Rectangle {
                                z: -1
                                anchors.fill: parent
                                anchors.margins: -3
                                radius: 6
                                color: C.hoverFg
                            }
                            Keys.onPressed: (e) => {
                                if (e.key === Qt.Key_Return || e.key === Qt.Key_Enter) {
                                    root.connectNet(root.selectedNet, text)
                                    e.accepted = true
                                } else if (e.key === Qt.Key_Escape) {
                                    root.selectedNet = ""
                                    e.accepted = true
                                }
                            }
                        }

                        Rectangle {
                            width: parent.width
                            height: 26
                            radius: 8
                            color: C.accentSoft
                            Text {
                                anchors.centerIn: parent
                                font.family: root.fontName
                                font.pixelSize: 11
                                color: root.cFg
                                text: "Conectar"
                            }
                            MouseArea {
                                anchors.fill: parent
                                onClicked: root.connectNet(root.selectedNet, passInput.text)
                            }
                        }
                    }

                    // lista de redes
                    ListView {
                        id: wifiList
                        width: parent.width
                        height: 190
                        clip: true
                        model: root.wifiNets

                        delegate: Rectangle {
                            required property var modelData
                            required property int index

                            width: wifiList.width
                            height: 30
                            radius: 8
                            color: netHover.containsMouse ? C.hoverFg : "transparent"

                            Row {
                                anchors {
                                    left: parent.left
                                    leftMargin: 8
                                    rightMargin: 8
                                    verticalCenter: parent.verticalCenter
                                }
                                spacing: 8
                                Text {
                                    font.family: root.fontName
                                    font.pixelSize: 11
                                    color: root.cFg
                                    text: modelData.signal > 75 ? "󰤨" : modelData.signal > 50 ? "󰤥" : modelData.signal > 25 ? "󰤢" : "󰤟"
                                }
                                Text {
                                    font.family: root.fontName
                                    font.pixelSize: 11
                                    color: root.cFg
                                    text: modelData.ssid
                                }
                                Text {
                                    font.family: root.fontName
                                    font.pixelSize: 10
                                    color: root.cDim
                                    text: (modelData.security === "" || modelData.security === "--") ? "" : "\uf023"
                                }
                            }

                            MouseArea {
                                id: netHover
                                anchors.fill: parent
                                hoverEnabled: true
                                onClicked: root.openNet(modelData)
                            }
                        }
                    }

                    Text {
                        width: parent.width
                        visible: root.errorText !== ""
                        wrapMode: Text.Wrap
                        font.family: root.fontName
                        font.pixelSize: 10
                        color: root.cRed
                        text: root.errorText
                    }
                }

                // ---- Brilho ----
                Column {
                    width: parent.width
                    spacing: 14
                    visible: root.mode === "bright"

                    Text {
                        font.family: root.fontName
                        font.pixelSize: 24
                        color: root.cFg
                        text: "☀  " + root.brightnessPct + "%"
                    }
                    SliderBar {
                        width: parent.width
                        value: root.brightnessPct
                        onMoved: (v) => root.setBrightness(v)
                    }
                    Row {
                        spacing: 8
                        Rectangle {
                            width: 60
                            height: 28
                            radius: 8
                            color: C.softFg
                            Text {
                                anchors.centerIn: parent
                                font.family: root.fontName
                                font.pixelSize: 14
                                color: root.cFg
                                text: "－"
                            }
                            MouseArea {
                                anchors.fill: parent
                                onClicked: root.setBrightness(Math.max(1, root.brightnessPct - 5))
                            }
                        }
                        Rectangle {
                            width: 60
                            height: 28
                            radius: 8
                            color: C.softFg
                            Text {
                                anchors.centerIn: parent
                                font.family: root.fontName
                                font.pixelSize: 14
                                color: root.cFg
                                text: "＋"
                            }
                            MouseArea {
                                anchors.fill: parent
                                onClicked: root.setBrightness(Math.min(100, root.brightnessPct + 5))
                            }
                        }
                    }
                    Text {
                        width: parent.width
                        visible: root.errorText !== ""
                        wrapMode: Text.Wrap
                        font.family: root.fontName
                        font.pixelSize: 10
                        color: root.cRed
                        text: root.errorText
                    }
                }

                // ---- Volume ----
                Column {
                    width: parent.width
                    spacing: 14
                    visible: root.mode === "vol"

                    Row {
                        spacing: 10
                        Text {
                            font.family: root.fontName
                            font.pixelSize: 24
                            color: root.cFg
                            text: root.volumeMuted ? "  mudo" : "󰕾  " + root.volumePct + "%"
                            MouseArea {
                                anchors.fill: parent
                                anchors.margins: -4
                                onClicked: root.toggleMute()
                            }
                        }
                    }

                    SliderBar {
                        width: parent.width
                        value: root.volumePct
                        onMoved: (v) => root.setVolume(v)
                    }

                    // equalizer
                    Row {
                        id: eq
                        spacing: 4
                        Repeater {
                            model: 9
                            Rectangle {
                                width: 8
                                radius: 3
                                height: 4
                                color: root.cAccent
                                Behavior on height { NumberAnimation { duration: 140 } }
                            }
                        }
                    }

                    Timer {
                        interval: 160
                        repeat: true
                        running: root.mode === "vol" && root.shown
                        onTriggered: {
                            const max = 34 * Math.max(0.12, root.volumePct / 100)
                            for (let i = 0; i < eq.children.length; i++)
                                eq.children[i].height = 4 + Math.random() * max
                        }
                    }

                    Text {
                        font.family: root.fontName
                        font.pixelSize: 10
                        color: root.cDim
                        text: "clique no ícone para mutar"
                    }
                }
            }
        }
    }
}
