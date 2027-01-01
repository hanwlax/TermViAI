import AppKit
import WebKit

let app = NSApplication.shared
let base = URL(fileURLWithPath: FileManager.default.currentDirectoryPath).appendingPathComponent(
  "../docs/termviai/ux-v1")
let out = URL(fileURLWithPath: FileManager.default.currentDirectoryPath).appendingPathComponent(
  "target/ux-audit/design")
let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 1280, height: 820))
let window = NSWindow(
  contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
window.contentView = view
func source(_ name: String) -> String {
  try! String(contentsOf: base.appendingPathComponent(name), encoding: .utf8)
}
class Render: NSObject, WKNavigationDelegate {
  var i = 0
  let scenes =
    (try! JSONSerialization.jsonObject(with: source("coverage.json").data(using: .utf8)!)
    as! [String: Any])["scenes"] as! [[String: String]]
  func webView(_ w: WKWebView, didFinish nav: WKNavigation!) {
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) { self.next() }
  }
  func next() {
    if i == scenes.count {
      print("Rendered", i)
      exit(0)
    }
    let id = scenes[i]["id"]!
    view.evaluateJavaScript("capture('\(id)')") { data, error in
      guard let text = data as? String else {
        print(id, error as Any)
        exit(1)
      }
      try! text.write(
        to: out.appendingPathComponent(id + ".json"), atomically: true, encoding: .utf8)
      let config = WKSnapshotConfiguration()
      config.snapshotWidth = NSNumber(value: 1280 / view.window!.backingScaleFactor)
      view.takeSnapshot(with: config) { im, err in
        guard let image = im, let bitmap = NSBitmapImageRep(data: image.tiffRepresentation!) else {
          print(id, err as Any)
          exit(1)
        }
        try! bitmap.representation(using: .png, properties: [:])!.write(
          to: out.appendingPathComponent(id + ".png"))
        self.i += 1
        self.next()
      }
    }
  }
}
let render = Render()
view.navigationDelegate = render
let html = """
  <!doctype html><meta charset="utf-8"><style>
  \(source("index.html").components(separatedBy:"\n").filter{$0.hasPrefix("@font-face")}.joined(separator:"\n"))
  body{margin:0}#tvapp{width:1280px;height:820px;}
  \(source("product.css"))
  </style>
  <div id="tvapp" data-platform="macOS"></div>
  <script>
  \(source("icons.js"))
  \(source("product.js").replacingOccurrences(of: "<svg aria-hidden", with: "<svg data-icon='${k}' aria-hidden"))
  const root=document.getElementById('tvapp');
  const demo=termDesign(root,{scene:"home",theme:"Ink",platform:"macOS"});
  function capture(id){
   if(!demo.entries.some(e=>e.id===id)) throw Error(id);demo.go(id)
   const box=e=>{let {x,y,width,height}=e.getBoundingClientRect();return [x,y,width,height]}
   const labels=[...root.querySelectorAll('*')].flatMap(e=>[...e.childNodes].filter(n=>n.nodeType===3&&n.textContent.trim()).map(n=>{let r=new Range();r.selectNodeContents(n);return [n.textContent.trim(),...box(r)]})).filter(t=>t[3]>0);
   const panels=[...root.querySelectorAll('.top,.rail,.modal,.pop,.pane,.tile,.input,.status,.box,.section,.foot,.navitem,.title,.toast')].map(e=>[e.className,...box(e)]);
   const parents=new Map([...root.querySelectorAll('*')].map((node,i)=>[node,i]));
   const controls=[...root.querySelectorAll('button,.input,.seg,.tab,.mark,.note,.empty,.toggle,svg,kbd,.panehead')].map(e=>{
     const text=e.getAttribute('data-icon') || e.getAttribute('aria-label') ||
       e.querySelector('input')?.getAttribute('aria-label') || e.innerText?.trim() || '';
     const parent=e.closest('.modal,.pop,.rail,.top,.pane,.page');
     return [e.localName==='svg'?'svg':e.getAttribute('class')||e.localName,text,...box(e),
       parent?.classList[0],e.getAttribute('data-go'),parents.get(e.parentElement)];
   });
   return JSON.stringify({id,labels,panels,controls})
  }
  </script>
  """
let doc = out.appendingPathComponent("render.html")
let local = html.replacingOccurrences(
  of: "../../../assets/fonts/",
  with: base.appendingPathComponent("../../../assets/fonts/").standardizedFileURL.absoluteString)
try! local.write(to: doc, atomically: true, encoding: .utf8)
view.loadFileURL(
  doc, allowingReadAccessTo: base.appendingPathComponent("../../../").standardizedFileURL)
DispatchQueue.main.asyncAfter(deadline: .now() + 60) {
  print("Timeout")
  exit(1)
}
app.run()
