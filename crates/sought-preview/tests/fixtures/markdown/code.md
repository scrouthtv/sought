Source: [0002-facebook-react.md](markdown-export/0002-facebook-react.md#L45) | Repository: facebook/react | Repository URL: https://github.com/facebook/react | Markdown source: README.md | SHA: c1a8c800546e36fb2d753deae93bb4a6f42982d4 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsx
import { createRoot } from 'react-dom/client';

function HelloMessage({ name }) {
  return <div>Hello {name}</div>;
}

const root = createRoot(document.getElementById('container'));
root.render(<HelloMessage name="Taylor" />);
~~~

Source: [0003-Significant-Gravitas-AutoGPT.md](markdown-export/0003-Significant-Gravitas-AutoGPT.md#L72) | Repository: Significant-Gravitas/AutoGPT | Repository URL: https://github.com/Significant-Gravitas/AutoGPT | Markdown source: README.md | SHA: a139cd2e866a618f5cec2630cff068e970170959 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~shell
$ ./run
Usage: cli.py [OPTIONS] COMMAND [ARGS]...

Options:
  --help  Show this message and exit.

Commands:
  agent      Commands to create, start and stop agents
  arena      Commands to enter the arena
  benchmark  Commands to start the benchmark and list tests and categories
  setup      Installs dependencies needed for your system.
~~~

Source: [0005-trimstray-the-book-of-secret-knowledge.md](markdown-export/0005-trimstray-the-book-of-secret-knowledge.md#L65) | Repository: trimstray/the-book-of-secret-knowledge | Repository URL: https://github.com/trimstray/the-book-of-secret-knowledge | Markdown source: README.md | SHA: b45b47d547565484e3a8dd09e1359317dca1ecd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~diff
+ This repository is not meant to contain everything but only good quality stuff.
~~~

Source: [0005-trimstray-the-book-of-secret-knowledge.md](markdown-export/0005-trimstray-the-book-of-secret-knowledge.md#L1736) | Repository: trimstray/the-book-of-secret-knowledge | Repository URL: https://github.com/trimstray/the-book-of-secret-knowledge | Markdown source: README.md | SHA: b45b47d547565484e3a8dd09e1359317dca1ecd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bash
exec $SHELL -l
~~~

Source: [0005-trimstray-the-book-of-secret-knowledge.md](markdown-export/0005-trimstray-the-book-of-secret-knowledge.md#L1742) | Repository: trimstray/the-book-of-secret-knowledge | Repository URL: https://github.com/trimstray/the-book-of-secret-knowledge | Markdown source: README.md | SHA: b45b47d547565484e3a8dd09e1359317dca1ecd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bash
disown -a && exit
~~~

Source: [0005-trimstray-the-book-of-secret-knowledge.md](markdown-export/0005-trimstray-the-book-of-secret-knowledge.md#L1748) | Repository: trimstray/the-book-of-secret-knowledge | Repository URL: https://github.com/trimstray/the-book-of-secret-knowledge | Markdown source: README.md | SHA: b45b47d547565484e3a8dd09e1359317dca1ecd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bash
kill -9 $$
unset HISTFILE && exit
~~~

Source: [0005-trimstray-the-book-of-secret-knowledge.md](markdown-export/0005-trimstray-the-book-of-secret-knowledge.md#L1755) | Repository: trimstray/the-book-of-secret-knowledge | Repository URL: https://github.com/trimstray/the-book-of-secret-knowledge | Markdown source: README.md | SHA: b45b47d547565484e3a8dd09e1359317dca1ecd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bash
true && echo success
false || echo failed
~~~

Source: [0005-trimstray-the-book-of-secret-knowledge.md](markdown-export/0005-trimstray-the-book-of-secret-knowledge.md#L1762) | Repository: trimstray/the-book-of-secret-knowledge | Repository URL: https://github.com/trimstray/the-book-of-secret-knowledge | Markdown source: README.md | SHA: b45b47d547565484e3a8dd09e1359317dca1ecd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bash
some_command > >(/bin/cmd_for_stdout) 2> >(/bin/cmd_for_stderr)
~~~

Source: [0005-trimstray-the-book-of-secret-knowledge.md](markdown-export/0005-trimstray-the-book-of-secret-knowledge.md#L1768) | Repository: trimstray/the-book-of-secret-knowledge | Repository URL: https://github.com/trimstray/the-book-of-secret-knowledge | Markdown source: README.md | SHA: b45b47d547565484e3a8dd09e1359317dca1ecd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bash
(some_command 2>&1 1>&3 | tee errorlog ) 3>&1 1>&2 | tee stdoutlog
~~~

Source: [0005-trimstray-the-book-of-secret-knowledge.md](markdown-export/0005-trimstray-the-book-of-secret-knowledge.md#L1774) | Repository: trimstray/the-book-of-secret-knowledge | Repository URL: https://github.com/trimstray/the-book-of-secret-knowledge | Markdown source: README.md | SHA: b45b47d547565484e3a8dd09e1359317dca1ecd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bash
history | \
awk '{CMD[$2]++;count++;}END { for (a in CMD)print CMD[a] " " CMD[a]/count*100 "% " a;}' | \
grep -v "./" | \
column -c3 -s " " -t | \
sort -nr | nl |  head -n 20
~~~

Source: [0005-trimstray-the-book-of-secret-knowledge.md](markdown-export/0005-trimstray-the-book-of-secret-knowledge.md#L1784) | Repository: trimstray/the-book-of-secret-knowledge | Repository URL: https://github.com/trimstray/the-book-of-secret-knowledge | Markdown source: README.md | SHA: b45b47d547565484e3a8dd09e1359317dca1ecd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bash
function sterile() {

  history | awk '$2 != "history" { $1=""; print $0 }' | egrep -vi "\
curl\b+.*(-E|--cert)\b+.*\b*|\
curl\b+.*--pass\b+.*\b*|\
curl\b+.*(-U|--proxy-user).*:.*\b*|\
curl\b+.*(-u|--user).*:.*\b*
.*(-H|--header).*(token|auth.*)\b+.*|\
wget\b+.*--.*password\b+.*\b*|\
http.?://.+:.+@.*\
" > $HOME/histbuff; history -r $HOME/histbuff;

}

export PROMPT_COMMAND="sterile"
~~~

Source: [0005-trimstray-the-book-of-secret-knowledge.md](markdown-export/0005-trimstray-the-book-of-secret-knowledge.md#L1806) | Repository: trimstray/the-book-of-secret-knowledge | Repository URL: https://github.com/trimstray/the-book-of-secret-knowledge | Markdown source: README.md | SHA: b45b47d547565484e3a8dd09e1359317dca1ecd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bash
cp filename{,.orig}
~~~

Source: [0005-trimstray-the-book-of-secret-knowledge.md](markdown-export/0005-trimstray-the-book-of-secret-knowledge.md#L1812) | Repository: trimstray/the-book-of-secret-knowledge | Repository URL: https://github.com/trimstray/the-book-of-secret-knowledge | Markdown source: README.md | SHA: b45b47d547565484e3a8dd09e1359317dca1ecd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bash
>filename
~~~

Source: [0008-electron-electron.md](markdown-export/0008-electron-electron.md#L29) | Repository: electron/electron | Repository URL: https://github.com/electron/electron | Markdown source: README.md | SHA: d45d3cfe501d9bf03e196f3286e2e56f4d5d26e4 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sh
npm install electron --save-dev
~~~

Source: [0008-electron-electron.md](markdown-export/0008-electron-electron.md#L59) | Repository: electron/electron | Repository URL: https://github.com/electron/electron | Markdown source: README.md | SHA: d45d3cfe501d9bf03e196f3286e2e56f4d5d26e4 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sh
git clone https://github.com/electron/electron-quick-start
cd electron-quick-start
npm install
npm start
~~~

Source: [0008-electron-electron.md](markdown-export/0008-electron-electron.md#L79) | Repository: electron/electron | Repository URL: https://github.com/electron/electron | Markdown source: README.md | SHA: d45d3cfe501d9bf03e196f3286e2e56f4d5d26e4 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~javascript
const electron = require('electron')
const proc = require('node:child_process')

// will print something similar to /Users/maf/.../Electron
console.log(electron)

// spawn Electron
const child = proc.spawn(electron)
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L169) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~js
import axios, {isCancel, AxiosError} from 'axios';
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L175) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~js
import axios from 'axios';

console.log(axios.isCancel('something'));
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L183) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~js
const axios = require('axios');

console.log(axios.isCancel('something'));
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L192) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~js
const axios = require('axios/dist/browser/axios.cjs'); // browser commonJS bundle (ES2017)
// const axios = require('axios/dist/node/axios.cjs'); // node commonJS bundle (ES2017)
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L201) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~html
<script src="https://cdn.jsdelivr.net/npm/axios@1.1.2/dist/axios.min.js"></script>
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L207) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~html
<script src="https://unpkg.com/axios@1.1.2/dist/axios.min.js"></script>
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L216) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~js
import axios from 'axios';
//const axios = require('axios'); // legacy way

// Make a request for a user with a given ID
axios.get('/user?ID=12345')
  .then(function (response) {
    // handle success
    console.log(response);
  })
  .catch(function (error) {
    // handle error
    console.log(error);
  })
  .finally(function () {
    // always executed
  });

// Optionally the request above could also be done as
axios.get('/user', {
    params: {
      ID: 12345
    }
  })
  .then(function (response) {
    console.log(response);
  })
  .catch(function (error) {
    console.log(error);
  })
  .finally(function () {
    // always executed
  });

// Want to use async/await? Add the `async` keyword to your outer function/method.
async function getUser() {
  try {
    const response = await axios.get('/user?ID=12345');
    console.log(response);
  } catch (error) {
    console.error(error);
  }
}
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L266) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~js
axios.post('/user', {
    firstName: 'Fred',
    lastName: 'Flintstone'
  })
  .then(function (response) {
    console.log(response);
  })
  .catch(function (error) {
    console.log(error);
  });
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L281) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~js
function getUserAccount() {
  return axios.get('/user/12345');
}

function getUserPermissions() {
  return axios.get('/user/12345/permissions');
}

Promise.all([getUserAccount(), getUserPermissions()])
  .then(function (results) {
    const acct = results[0];
    const perm = results[1];
  });
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L303) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~js
// Send a POST request
axios({
  method: 'post',
  url: '/user/12345',
  data: {
    firstName: 'Fred',
    lastName: 'Flintstone'
  }
});
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L315) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~js
// GET request for remote image in node.js
axios({
  method: 'get',
  url: 'https://bit.ly/2mTM3nY',
  responseType: 'stream'
})
  .then(function (response) {
    response.data.pipe(fs.createWriteStream('ada_lovelace.jpg'))
  });
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L329) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~js
// Send a GET request (default method)
axios('/user/12345');
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L1230) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~html
<form id="form">
  <input type="text" name="foo" value="1">
  <input type="text" name="deep.prop" value="2">
  <input type="text" name="deep prop spaced" value="3">
  <input type="text" name="baz" value="4">
  <input type="text" name="baz" value="5">

  <select name="user.age">
    <option value="value1">Value 1</option>
    <option value="value2" selected>Value 2</option>
    <option value="value3">Value 3</option>
  </select>

  <input type="submit" value="Save">
</form>
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L1365) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ts
  axios.interceptors.request.use((request: InternalAxiosRequestConfig) => {
      request.headers.set('My-header', 'value');

      request.headers.set({
        "My-set-header1": "my-set-value1",
        "My-set-header2": "my-set-value2"
      });
      
      request.headers.set('User-Agent', false); // disable subsequent setting the header by Axios

      request.headers.setContentType('text/plain');
    
      request.headers['My-set-header2'] = 'newValue' // direct access is deprecated
    
      return request;
    }
  );
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L1430) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ts
set(headerName, value: Axios, rewrite?: boolean);
set(headerName, value, rewrite?: (this: AxiosHeaders, value: string, name: string, headers: RawAxiosHeaders) => boolean);
set(headers?: RawAxiosHeaders | AxiosHeaders | string, rewrite?: boolean);
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L1455) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ts
const headers = new AxiosHeaders({
  'Content-Type': 'multipart/form-data; boundary=Asrf456BGe4h'
});

console.log(headers.get('Content-Type')); 
// multipart/form-data; boundary=Asrf456BGe4h

console.log(headers.get('Content-Type', true)); // parse key-value pairs from a string separated with \s,;= delimiters:
// [Object: null prototype] {
//   'multipart/form-data': undefined,
//    boundary: 'Asrf456BGe4h'
// }


console.log(headers.get('Content-Type', (value, name, headers) => {
  return String(value).replace(/a/g, 'ZZZ');
}));
// multipZZZrt/form-dZZZtZZZ; boundZZZry=Asrf456BGe4h

console.log(headers.get('Content-Type', /boundary=(\w+)/)?.[0]);
// boundary=Asrf456BGe4h

~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L1507) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ts
const headers = new AxiosHeaders({
  'foo': '1',
  'x-foo': '2',
  'x-bar': '3',
});

console.log(headers.clear(/^x-/)); // true

console.log(headers.toJSON()); // [Object: null prototype] { foo: '1' }
~~~

Source: [0009-axios-axios.md](markdown-export/0009-axios-axios.md#L1607) | Repository: axios/axios | Repository URL: https://github.com/axios/axios | Markdown source: README.md | SHA: f012e446ca4da409fed706727493881972ecc666 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~typescript
let user: User = null;
try {
  const { data } = await axios.get('/user?ID=12345');
  user = data.userDetails;
} catch (error) {
  if (axios.isAxiosError(error)) {
    handleAxiosError(error);
  } else {
    handleUnexpectedError(error);
  }
}
~~~

Source: [0010-facebook-create-react-app.md](markdown-export/0010-facebook-create-react-app.md#L16) | Repository: facebook/create-react-app | Repository URL: https://github.com/facebook/create-react-app | Markdown source: README.md | SHA: 4672c9f993d280c2ad4161f23c8fa5d267a032e5 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sh
npx create-react-app my-app
cd my-app
npm start
~~~

Source: [0010-facebook-create-react-app.md](markdown-export/0010-facebook-create-react-app.md#L48) | Repository: facebook/create-react-app | Repository URL: https://github.com/facebook/create-react-app | Markdown source: README.md | SHA: 4672c9f993d280c2ad4161f23c8fa5d267a032e5 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sh
npx create-react-app my-app
~~~

Source: [0010-facebook-create-react-app.md](markdown-export/0010-facebook-create-react-app.md#L56) | Repository: facebook/create-react-app | Repository URL: https://github.com/facebook/create-react-app | Markdown source: README.md | SHA: 4672c9f993d280c2ad4161f23c8fa5d267a032e5 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sh
npm init react-app my-app
~~~

Source: [0010-facebook-create-react-app.md](markdown-export/0010-facebook-create-react-app.md#L64) | Repository: facebook/create-react-app | Repository URL: https://github.com/facebook/create-react-app | Markdown source: README.md | SHA: 4672c9f993d280c2ad4161f23c8fa5d267a032e5 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sh
yarn create react-app my-app
~~~

Source: [0010-facebook-create-react-app.md](markdown-export/0010-facebook-create-react-app.md#L97) | Repository: facebook/create-react-app | Repository URL: https://github.com/facebook/create-react-app | Markdown source: README.md | SHA: 4672c9f993d280c2ad4161f23c8fa5d267a032e5 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sh
cd my-app
~~~

Source: [0011-mrdoob-three.js.md](markdown-export/0011-mrdoob-three.js.md#L26) | Repository: mrdoob/three.js | Repository URL: https://github.com/mrdoob/three.js | Markdown source: README.md | SHA: 1f5a1f87f2426706b7603dc9d66c09a1a29d9a06 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~javascript
import * as THREE from 'three';

const width = window.innerWidth, height = window.innerHeight;

// init

const camera = new THREE.PerspectiveCamera( 70, width / height, 0.01, 10 );
camera.position.z = 1;

const scene = new THREE.Scene();

const geometry = new THREE.BoxGeometry( 0.2, 0.2, 0.2 );
const material = new THREE.MeshNormalMaterial();

const mesh = new THREE.Mesh( geometry, material );
scene.add( mesh );

const renderer = new THREE.WebGLRenderer( { antialias: true } );
renderer.setSize( width, height );
renderer.setAnimationLoop( animation );
document.body.appendChild( renderer.domElement );

// animation

function animation( time ) {

	mesh.rotation.x = time / 2000;
	mesh.rotation.y = time / 1000;

	renderer.render( scene, camera );

}
~~~

Source: [0011-mrdoob-three.js.md](markdown-export/0011-mrdoob-three.js.md#L67) | Repository: mrdoob/three.js | Repository URL: https://github.com/mrdoob/three.js | Markdown source: README.md | SHA: 1f5a1f87f2426706b7603dc9d66c09a1a29d9a06 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sh
git clone --depth=1 https://github.com/mrdoob/three.js.git
~~~

Source: [0013-microsoft-terminal.md](markdown-export/0013-microsoft-terminal.md#L48) | Repository: microsoft/terminal | Repository URL: https://github.com/microsoft/terminal | Markdown source: README.md | SHA: 462731aa594b6ccb05b6777c9b2d3b25e0f6b265 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~powershell
# NOTE: If you are using PowerShell 7+, please run
# Import-Module Appx -UseWindowsPowerShell
# before using Add-AppxPackage.

Add-AppxPackage Microsoft.WindowsTerminal_<versionNumber>.msixbundle
~~~

Source: [0013-microsoft-terminal.md](markdown-export/0013-microsoft-terminal.md#L71) | Repository: microsoft/terminal | Repository URL: https://github.com/microsoft/terminal | Markdown source: README.md | SHA: 462731aa594b6ccb05b6777c9b2d3b25e0f6b265 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~powershell
winget install --id Microsoft.WindowsTerminal -e
~~~

Source: [0013-microsoft-terminal.md](markdown-export/0013-microsoft-terminal.md#L83) | Repository: microsoft/terminal | Repository URL: https://github.com/microsoft/terminal | Markdown source: README.md | SHA: 462731aa594b6ccb05b6777c9b2d3b25e0f6b265 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~powershell
choco install microsoft-windows-terminal
~~~

Source: [0013-microsoft-terminal.md](markdown-export/0013-microsoft-terminal.md#L89) | Repository: microsoft/terminal | Repository URL: https://github.com/microsoft/terminal | Markdown source: README.md | SHA: 462731aa594b6ccb05b6777c9b2d3b25e0f6b265 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~powershell
choco upgrade microsoft-windows-terminal
~~~

Source: [0013-microsoft-terminal.md](markdown-export/0013-microsoft-terminal.md#L103) | Repository: microsoft/terminal | Repository URL: https://github.com/microsoft/terminal | Markdown source: README.md | SHA: 462731aa594b6ccb05b6777c9b2d3b25e0f6b265 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~powershell
scoop bucket add extras
scoop install windows-terminal
~~~

Source: [0013-microsoft-terminal.md](markdown-export/0013-microsoft-terminal.md#L110) | Repository: microsoft/terminal | Repository URL: https://github.com/microsoft/terminal | Markdown source: README.md | SHA: 462731aa594b6ccb05b6777c9b2d3b25e0f6b265 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~powershell
scoop update windows-terminal
~~~

Source: [0013-microsoft-terminal.md](markdown-export/0013-microsoft-terminal.md#L341) | Repository: microsoft/terminal | Repository URL: https://github.com/microsoft/terminal | Markdown source: README.md | SHA: 462731aa594b6ccb05b6777c9b2d3b25e0f6b265 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~shell
git submodule update --init --recursive
~~~

Source: [0013-microsoft-terminal.md](markdown-export/0013-microsoft-terminal.md#L350) | Repository: microsoft/terminal | Repository URL: https://github.com/microsoft/terminal | Markdown source: README.md | SHA: 462731aa594b6ccb05b6777c9b2d3b25e0f6b265 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~powershell
Import-Module .\tools\OpenConsole.psm1
Set-MsBuildDevEnvironment
Invoke-OpenConsoleBuild
~~~

Source: [0013-microsoft-terminal.md](markdown-export/0013-microsoft-terminal.md#L358) | Repository: microsoft/terminal | Repository URL: https://github.com/microsoft/terminal | Markdown source: README.md | SHA: 462731aa594b6ccb05b6777c9b2d3b25e0f6b265 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~shell
.\tools\razzle.cmd
bcz
~~~

Source: [0014-denoland-deno.md](markdown-export/0014-denoland-deno.md#L27) | Repository: denoland/deno | Repository URL: https://github.com/denoland/deno | Markdown source: README.md | SHA: f05e94b89b3e108ee1febce590a14a10c9d60a91 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sh
curl -fsSL https://deno.land/install.sh | sh
~~~

Source: [0014-denoland-deno.md](markdown-export/0014-denoland-deno.md#L33) | Repository: denoland/deno | Repository URL: https://github.com/denoland/deno | Markdown source: README.md | SHA: f05e94b89b3e108ee1febce590a14a10c9d60a91 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~powershell
irm https://deno.land/install.ps1 | iex
~~~

Source: [0014-denoland-deno.md](markdown-export/0014-denoland-deno.md#L39) | Repository: denoland/deno | Repository URL: https://github.com/denoland/deno | Markdown source: README.md | SHA: f05e94b89b3e108ee1febce590a14a10c9d60a91 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sh
brew install deno
~~~

Source: [0014-denoland-deno.md](markdown-export/0014-denoland-deno.md#L45) | Repository: denoland/deno | Repository URL: https://github.com/denoland/deno | Markdown source: README.md | SHA: f05e94b89b3e108ee1febce590a14a10c9d60a91 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~powershell
choco install deno
~~~

Source: [0014-denoland-deno.md](markdown-export/0014-denoland-deno.md#L60) | Repository: denoland/deno | Repository URL: https://github.com/denoland/deno | Markdown source: README.md | SHA: f05e94b89b3e108ee1febce590a14a10c9d60a91 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ts
Deno.serve((_req: Request) => {
  return new Response("Hello, world!");
});
~~~

Source: [0015-ryanmcdermott-clean-code-javascript.md](markdown-export/0015-ryanmcdermott-clean-code-javascript.md#L52) | Repository: ryanmcdermott/clean-code-javascript | Repository URL: https://github.com/ryanmcdermott/clean-code-javascript | Markdown source: README.md | SHA: f1159781a14931d4e24c19a37cc5ab4d62780d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~javascript
const yyyymmdstr = moment().format("YYYY/MM/DD");
~~~

Source: [0015-ryanmcdermott-clean-code-javascript.md](markdown-export/0015-ryanmcdermott-clean-code-javascript.md#L58) | Repository: ryanmcdermott/clean-code-javascript | Repository URL: https://github.com/ryanmcdermott/clean-code-javascript | Markdown source: README.md | SHA: f1159781a14931d4e24c19a37cc5ab4d62780d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~javascript
const currentDate = moment().format("YYYY/MM/DD");
~~~

Source: [0015-ryanmcdermott-clean-code-javascript.md](markdown-export/0015-ryanmcdermott-clean-code-javascript.md#L68) | Repository: ryanmcdermott/clean-code-javascript | Repository URL: https://github.com/ryanmcdermott/clean-code-javascript | Markdown source: README.md | SHA: f1159781a14931d4e24c19a37cc5ab4d62780d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~javascript
getUserInfo();
getClientData();
getCustomerRecord();
~~~

Source: [0015-ryanmcdermott-clean-code-javascript.md](markdown-export/0015-ryanmcdermott-clean-code-javascript.md#L76) | Repository: ryanmcdermott/clean-code-javascript | Repository URL: https://github.com/ryanmcdermott/clean-code-javascript | Markdown source: README.md | SHA: f1159781a14931d4e24c19a37cc5ab4d62780d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~javascript
getUser();
~~~

Source: [0015-ryanmcdermott-clean-code-javascript.md](markdown-export/0015-ryanmcdermott-clean-code-javascript.md#L94) | Repository: ryanmcdermott/clean-code-javascript | Repository URL: https://github.com/ryanmcdermott/clean-code-javascript | Markdown source: README.md | SHA: f1159781a14931d4e24c19a37cc5ab4d62780d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~javascript
// What the heck is 86400000 for?
setTimeout(blastOff, 86400000);
~~~

Source: [0015-ryanmcdermott-clean-code-javascript.md](markdown-export/0015-ryanmcdermott-clean-code-javascript.md#L101) | Repository: ryanmcdermott/clean-code-javascript | Repository URL: https://github.com/ryanmcdermott/clean-code-javascript | Markdown source: README.md | SHA: f1159781a14931d4e24c19a37cc5ab4d62780d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~javascript
// Declare them as capitalized named constants.
const MILLISECONDS_PER_DAY = 60 * 60 * 24 * 1000; //86400000;

setTimeout(blastOff, MILLISECONDS_PER_DAY);
~~~

Source: [0015-ryanmcdermott-clean-code-javascript.md](markdown-export/0015-ryanmcdermott-clean-code-javascript.md#L114) | Repository: ryanmcdermott/clean-code-javascript | Repository URL: https://github.com/ryanmcdermott/clean-code-javascript | Markdown source: README.md | SHA: f1159781a14931d4e24c19a37cc5ab4d62780d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~javascript
const address = "One Infinite Loop, Cupertino 95014";
const cityZipCodeRegex = /^[^,\\]+[,\\\s]+(.+?)\s*(\d{5})?$/;
saveCityZipCode(
  address.match(cityZipCodeRegex)[1],
  address.match(cityZipCodeRegex)[2]
);
~~~

Source: [0015-ryanmcdermott-clean-code-javascript.md](markdown-export/0015-ryanmcdermott-clean-code-javascript.md#L125) | Repository: ryanmcdermott/clean-code-javascript | Repository URL: https://github.com/ryanmcdermott/clean-code-javascript | Markdown source: README.md | SHA: f1159781a14931d4e24c19a37cc5ab4d62780d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~javascript
const address = "One Infinite Loop, Cupertino 95014";
const cityZipCodeRegex = /^[^,\\]+[,\\\s]+(.+?)\s*(\d{5})?$/;
const [_, city, zipCode] = address.match(cityZipCodeRegex) || [];
saveCityZipCode(city, zipCode);
~~~

Source: [0016-nvbn-thefuck.md](markdown-export/0016-nvbn-thefuck.md#L388) | Repository: nvbn/thefuck | Repository URL: https://github.com/nvbn/thefuck | Markdown source: README.md | SHA: 8182035492ec293007a8ffcbb9fbb7236b0b0dac | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~python
match(command: Command) -> bool
get_new_command(command: Command) -> str | list[str]
~~~

Source: [0016-nvbn-thefuck.md](markdown-export/0016-nvbn-thefuck.md#L395) | Repository: nvbn/thefuck | Repository URL: https://github.com/nvbn/thefuck | Markdown source: README.md | SHA: 8182035492ec293007a8ffcbb9fbb7236b0b0dac | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~python
side_effect(old_command: Command, fixed_command: str) -> None
~~~

Source: [0016-nvbn-thefuck.md](markdown-export/0016-nvbn-thefuck.md#L412) | Repository: nvbn/thefuck | Repository URL: https://github.com/nvbn/thefuck | Markdown source: README.md | SHA: 8182035492ec293007a8ffcbb9fbb7236b0b0dac | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~python
def match(command):
    return ('permission denied' in command.output.lower()
            or 'EACCES' in command.output)


def get_new_command(command):
    return 'sudo {}'.format(command.script)

# Optional:
enabled_by_default = True

def side_effect(command, fixed_command):
    subprocess.call('chmod 777 .', shell=True)

priority = 1000  # Lower first, default is 1000

requires_output = True
~~~

Source: [0016-nvbn-thefuck.md](markdown-export/0016-nvbn-thefuck.md#L459) | Repository: nvbn/thefuck | Repository URL: https://github.com/nvbn/thefuck | Markdown source: README.md | SHA: 8182035492ec293007a8ffcbb9fbb7236b0b0dac | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~python
rules = ['sudo', 'no_command']
exclude_rules = ['git_push']
require_confirmation = True
wait_command = 10
no_colors = False
priority = {'sudo': 100, 'no_command': 9999}
debug = False
history_limit = 9999
wait_slow_command = 20
slow_commands = ['react-native', 'gradle']
num_close_matches = 5
~~~

Source: [0020-gin-gonic-gin.md](markdown-export/0020-gin-gonic-gin.md#L55) | Repository: gin-gonic/gin | Repository URL: https://github.com/gin-gonic/gin | Markdown source: README.md | SHA: e007bf2fbbb52d82bf78b59005c8eacfca4c33fd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~go
package main

import (
  "net/http"

  "github.com/gin-gonic/gin"
)

func main() {
  r := gin.Default()
  r.GET("/ping", func(c *gin.Context) {
    c.JSON(http.StatusOK, gin.H{
      "message": "pong",
    })
  })
  r.Run() // listen and serve on 0.0.0.0:8080 (for windows "localhost:8080")
}
~~~

Source: [0022-nvm-sh-nvm.md](markdown-export/0022-nvm-sh-nvm.md#L172) | Repository: nvm-sh/nvm | Repository URL: https://github.com/nvm-sh/nvm | Markdown source: README.md | SHA: 33df4cbf69efeb399f47eebdd9184ea6ac3648a7 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yaml
- name: Install nvm
  ansible.builtin.shell: >
    curl -o- https://raw.githubusercontent.com/nvm-sh/nvm/v0.39.7/install.sh | bash
  args:
    creates: "{{ ansible_env.HOME }}/.nvm/nvm.sh"
~~~

Source: [0022-nvm-sh-nvm.md](markdown-export/0022-nvm-sh-nvm.md#L640) | Repository: nvm-sh/nvm | Repository URL: https://github.com/nvm-sh/nvm | Markdown source: README.md | SHA: 33df4cbf69efeb399f47eebdd9184ea6ac3648a7 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~zsh
# place this after nvm initialization!
autoload -U add-zsh-hook

load-nvmrc() {
  local nvmrc_path
  nvmrc_path="$(nvm_find_nvmrc)"

  if [ -n "$nvmrc_path" ]; then
    local nvmrc_node_version
    nvmrc_node_version=$(nvm version "$(cat "${nvmrc_path}")")

    if [ "$nvmrc_node_version" = "N/A" ]; then
      nvm install
    elif [ "$nvmrc_node_version" != "$(nvm version)" ]; then
      nvm use
    fi
  elif [ -n "$(PWD=$OLDPWD nvm_find_nvmrc)" ] && [ "$(nvm version)" != "$(nvm version default)" ]; then
    echo "Reverting to nvm default version"
    nvm use default
  fi
}

add-zsh-hook chpwd load-nvmrc
load-nvmrc
~~~

Source: [0022-nvm-sh-nvm.md](markdown-export/0022-nvm-sh-nvm.md#L670) | Repository: nvm-sh/nvm | Repository URL: https://github.com/nvm-sh/nvm | Markdown source: README.md | SHA: 33df4cbf69efeb399f47eebdd9184ea6ac3648a7 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~fish
# ~/.config/fish/functions/nvm.fish
function nvm
  bass source ~/.nvm/nvm.sh --no-use ';' nvm $argv
end

# ~/.config/fish/functions/nvm_find_nvmrc.fish
function nvm_find_nvmrc
  bass source ~/.nvm/nvm.sh --no-use ';' nvm_find_nvmrc
end

# ~/.config/fish/functions/load_nvm.fish
function load_nvm --on-variable="PWD"
  set -l default_node_version (nvm version default)
  set -l node_version (nvm version)
  set -l nvmrc_path (nvm_find_nvmrc)
  if test -n "$nvmrc_path"
    set -l nvmrc_node_version (nvm version (cat $nvmrc_path))
    if test "$nvmrc_node_version" = "N/A"
      nvm install (cat $nvmrc_path)
    else if test "$nvmrc_node_version" != "$node_version"
      nvm use $nvmrc_node_version
    end
  else if test "$node_version" != "$default_node_version"
    echo "Reverting to default Node version"
    nvm use default
  end
end

# ~/.config/fish/config.fish
# You must call it on initialization or listening to directory switching won't work
load_nvm > /dev/stderr
~~~

Source: [0022-nvm-sh-nvm.md](markdown-export/0022-nvm-sh-nvm.md#L915) | Repository: nvm-sh/nvm | Repository URL: https://github.com/nvm-sh/nvm | Markdown source: README.md | SHA: 33df4cbf69efeb399f47eebdd9184ea6ac3648a7 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~shell
sudo chmod ugo-x /usr/libexec/path_helper
~~~

Source: [0022-nvm-sh-nvm.md](markdown-export/0022-nvm-sh-nvm.md#L940) | Repository: nvm-sh/nvm | Repository URL: https://github.com/nvm-sh/nvm | Markdown source: README.md | SHA: 33df4cbf69efeb399f47eebdd9184ea6ac3648a7 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~shell
zsh compinit: insecure directories, run compaudit for list.
Ignore insecure directories and continue [y] or abort compinit [n]? y
~~~

Source: [0023-tiangolo-fastapi.md](markdown-export/0023-tiangolo-fastapi.md#L137) | Repository: tiangolo/fastapi | Repository URL: https://github.com/tiangolo/fastapi | Markdown source: README.md | SHA: 874abf8c65e29de944cea8556dc4b9e5525f39bb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~console
$ pip install fastapi

---> 100%
~~~

Source: [0023-tiangolo-fastapi.md](markdown-export/0023-tiangolo-fastapi.md#L149) | Repository: tiangolo/fastapi | Repository URL: https://github.com/tiangolo/fastapi | Markdown source: README.md | SHA: 874abf8c65e29de944cea8556dc4b9e5525f39bb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~console
$ pip install "uvicorn[standard]"

---> 100%
~~~

Source: [0023-tiangolo-fastapi.md](markdown-export/0023-tiangolo-fastapi.md#L163) | Repository: tiangolo/fastapi | Repository URL: https://github.com/tiangolo/fastapi | Markdown source: README.md | SHA: 874abf8c65e29de944cea8556dc4b9e5525f39bb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~Python
from typing import Union

from fastapi import FastAPI

app = FastAPI()


@app.get("/")
def read_root():
    return {"Hello": "World"}


@app.get("/items/{item_id}")
def read_item(item_id: int, q: Union[str, None] = None):
    return {"item_id": item_id, "q": q}
~~~

Source: [0023-tiangolo-fastapi.md](markdown-export/0023-tiangolo-fastapi.md#L186) | Repository: tiangolo/fastapi | Repository URL: https://github.com/tiangolo/fastapi | Markdown source: README.md | SHA: 874abf8c65e29de944cea8556dc4b9e5525f39bb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~Python hl_lines="9  14"
from typing import Union

from fastapi import FastAPI

app = FastAPI()


@app.get("/")
async def read_root():
    return {"Hello": "World"}


@app.get("/items/{item_id}")
async def read_item(item_id: int, q: Union[str, None] = None):
    return {"item_id": item_id, "q": q}
~~~

Source: [0023-tiangolo-fastapi.md](markdown-export/0023-tiangolo-fastapi.md#L216) | Repository: tiangolo/fastapi | Repository URL: https://github.com/tiangolo/fastapi | Markdown source: README.md | SHA: 874abf8c65e29de944cea8556dc4b9e5525f39bb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~console
$ uvicorn main:app --reload

INFO:     Uvicorn running on http://127.0.0.1:8000 (Press CTRL+C to quit)
INFO:     Started reloader process [28720]
INFO:     Started server process [28722]
INFO:     Waiting for application startup.
INFO:     Application startup complete.
~~~

Source: [0023-tiangolo-fastapi.md](markdown-export/0023-tiangolo-fastapi.md#L245) | Repository: tiangolo/fastapi | Repository URL: https://github.com/tiangolo/fastapi | Markdown source: README.md | SHA: 874abf8c65e29de944cea8556dc4b9e5525f39bb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~JSON
{"item_id": 5, "q": "somequery"}
~~~

Source: [0023-tiangolo-fastapi.md](markdown-export/0023-tiangolo-fastapi.md#L278) | Repository: tiangolo/fastapi | Repository URL: https://github.com/tiangolo/fastapi | Markdown source: README.md | SHA: 874abf8c65e29de944cea8556dc4b9e5525f39bb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~Python hl_lines="4  9-12  25-27"
from typing import Union

from fastapi import FastAPI
from pydantic import BaseModel

app = FastAPI()


class Item(BaseModel):
    name: str
    price: float
    is_offer: Union[bool, None] = None


@app.get("/")
def read_root():
    return {"Hello": "World"}


@app.get("/items/{item_id}")
def read_item(item_id: int, q: Union[str, None] = None):
    return {"item_id": item_id, "q": q}


@app.put("/items/{item_id}")
def update_item(item_id: int, item: Item):
    return {"item_name": item.name, "item_id": item_id}
~~~

Source: [0023-tiangolo-fastapi.md](markdown-export/0023-tiangolo-fastapi.md#L346) | Repository: tiangolo/fastapi | Repository URL: https://github.com/tiangolo/fastapi | Markdown source: README.md | SHA: 874abf8c65e29de944cea8556dc4b9e5525f39bb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~Python
item_id: int
~~~

Source: [0023-tiangolo-fastapi.md](markdown-export/0023-tiangolo-fastapi.md#L352) | Repository: tiangolo/fastapi | Repository URL: https://github.com/tiangolo/fastapi | Markdown source: README.md | SHA: 874abf8c65e29de944cea8556dc4b9e5525f39bb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~Python
item: Item
~~~

Source: [0023-tiangolo-fastapi.md](markdown-export/0023-tiangolo-fastapi.md#L409) | Repository: tiangolo/fastapi | Repository URL: https://github.com/tiangolo/fastapi | Markdown source: README.md | SHA: 874abf8c65e29de944cea8556dc4b9e5525f39bb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~Python
    return {"item_name": item.name, "item_id": item_id}
~~~

Source: [0036-lydiahallie-javascript-questions.md](markdown-export/0036-lydiahallie-javascript-questions.md#L970) | Repository: lydiahallie/javascript-questions | Repository URL: https://github.com/lydiahallie/javascript-questions | Markdown source: README.md | SHA: ba440c7cd60a7d6a89f6c3ce1bca9a13f8dc5abe | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~html
<div onclick="console.log('first div')">
  <div onclick="console.log('second div')">
    <button onclick="console.log('button')">
      Click!
    </button>
  </div>
</div>
~~~

Source: [0036-lydiahallie-javascript-questions.md](markdown-export/0036-lydiahallie-javascript-questions.md#L999) | Repository: lydiahallie/javascript-questions | Repository URL: https://github.com/lydiahallie/javascript-questions | Markdown source: README.md | SHA: ba440c7cd60a7d6a89f6c3ce1bca9a13f8dc5abe | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~html
<div onclick="console.log('div')">
  <p onclick="console.log('p')">
    Click here!
  </p>
</div>
~~~

Source: [0040-gatsbyjs-gatsby.md](markdown-export/0040-gatsbyjs-gatsby.md#L96) | Repository: gatsbyjs/gatsby | Repository URL: https://github.com/gatsbyjs/gatsby | Markdown source: README.md | SHA: d4024c04292317f5a104d09931aa92ceba0391ac | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~shell
npm init gatsby
~~~

Source: [0040-gatsbyjs-gatsby.md](markdown-export/0040-gatsbyjs-gatsby.md#L106) | Repository: gatsbyjs/gatsby | Repository URL: https://github.com/gatsbyjs/gatsby | Markdown source: README.md | SHA: d4024c04292317f5a104d09931aa92ceba0391ac | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~shell
cd my-gatsby-site/
npm run develop
~~~

Source: [0043-ElemeFE-element.md](markdown-export/0043-ElemeFE-element.md#L71) | Repository: ElemeFE/element | Repository URL: https://github.com/ElemeFE/element | Markdown source: README.md | SHA: efac89b849e2d1139055a738a233d0104c531f8c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~shell
npm install element-ui -S
~~~

Source: [0052-rust-lang-rustlings.md](markdown-export/0052-rust-lang-rustlings.md#L57) | Repository: rust-lang/rustlings | Repository URL: https://github.com/rust-lang/rustlings | Markdown source: README.md | SHA: 8fac7a28bbebf9307dea94d4b51930675670997a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps1
Set-ExecutionPolicy -ExecutionPolicy RemoteSigned -Scope CurrentUser
~~~

Source: [0052-rust-lang-rustlings.md](markdown-export/0052-rust-lang-rustlings.md#L63) | Repository: rust-lang/rustlings | Repository URL: https://github.com/rust-lang/rustlings | Markdown source: README.md | SHA: 8fac7a28bbebf9307dea94d4b51930675670997a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps1
Start-BitsTransfer -Source https://raw.githubusercontent.com/rust-lang/rustlings/main/install.ps1 -Destination $env:TMP/install_rustlings.ps1; Unblock-File $env:TMP/install_rustlings.ps1; Invoke-Expression $env:TMP/install_rustlings.ps1
~~~

Source: [0053-traefik-traefik.md](markdown-export/0053-traefik-traefik.md#L105) | Repository: traefik/traefik | Repository URL: https://github.com/traefik/traefik | Markdown source: README.md | SHA: 26e4e516934bc7bbafa86d9e1114c45c800ad940 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~shell
./traefik --configFile=traefik.toml
~~~

Source: [0053-traefik-traefik.md](markdown-export/0053-traefik-traefik.md#L111) | Repository: traefik/traefik | Repository URL: https://github.com/traefik/traefik | Markdown source: README.md | SHA: 26e4e516934bc7bbafa86d9e1114c45c800ad940 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~shell
docker run -d -p 8080:8080 -p 80:80 -v $PWD/traefik.toml:/etc/traefik/traefik.toml traefik
~~~

Source: [0060-iamkun-dayjs.md](markdown-export/0060-iamkun-dayjs.md#L48) | Repository: iamkun/dayjs | Repository URL: https://github.com/iamkun/dayjs | Markdown source: README.md | SHA: 00bb88dddacfefeddce5df9ab86d85e5e72bca28 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~console
npm install dayjs --save
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L183) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~tsx
// Declaring type of props - see "Typing Component Props" for more examples
type AppProps = {
  message: string;
}; /* use `interface` if exporting so that consumers can extend */

// Easiest way to declare a Function Component; return type is inferred.
const App = ({ message }: AppProps) => <div>{message}</div>;

// you can choose annotate the return type so an error is raised if you accidentally return some other type
const App = ({ message }: AppProps): React.JSX.Element => <div>{message}</div>;

// you can also inline the type declaration; eliminates naming the prop types, but looks repetitive
const App = ({ message }: { message: string }) => <div>{message}</div>;

// Alternatively, you can use `React.FunctionComponent` (or `React.FC`), if you prefer.
// With latest React types and TypeScript 5.1. it's mostly a stylistic choice, otherwise discouraged.
const App: React.FunctionComponent<{ message: string }> = ({ message }) => (
  <div>{message}</div>
);
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L213) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~tsx
const App: React.FunctionComponent<{ message: string }> = ({ message }) => (
  <div>{message}</div>
);
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L231) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~tsx
// before React 18 types
const Title: React.FunctionComponent<{ title: string }> = ({
  children,
  title,
}) => <div title={title}>{children}</div>;
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L247) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ts
type Props = { foo: string };

// OK now, in future, error
const FunctionComponent: React.FunctionComponent<Props> = ({
  foo,
  children,
}: Props) => {
  return (
    <div>
      {foo} {children}
    </div>
  ); // OK
};

// Error now, in future, deprecated
const VoidFunctionComponent: React.VoidFunctionComponent<Props> = ({
  foo,
  children,
}) => {
  return (
    <div>
      {foo}
      {children}
    </div>
  );
};
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L296) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~tsx
const [state, setState] = useState(false);
// `state` is inferred to be a boolean
// `setState` only takes booleans
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L306) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~tsx
const [user, setUser] = useState<User | null>(null);

// later...
setUser(newUser);
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L315) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~tsx
const [user, setUser] = useState<User>({} as User);

// later...
setUser(newUser);
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L328) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ts
const memoizedCallback = useCallback(
  (param1: string, param2: number) => {
    console.log(param1, param2)
    return { ok: true }
  },
  [...],
);
/**
 * VSCode will show the following type:
 * const memoizedCallback:
 *  (param1: string, param2: number) => { ok: boolean }
 */
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L345) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ts
function useCallback<T extends (...args: any[]) => any>(
  callback: T,
  deps: DependencyList
): T;
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L354) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ts
function useCallback<T extends Function>(callback: T, deps: DependencyList): T;
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L360) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ts
// @ts-expect-error Parameter 'e' implicitly has 'any' type.
useCallback((e) => {}, []);
// Explicit 'any' type.
useCallback((e: any) => {}, []);
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L371) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~tsx
import { useReducer } from "react";

const initialState = { count: 0 };

type ACTIONTYPE =
  | { type: "increment"; payload: number }
  | { type: "decrement"; payload: string };

function reducer(state: typeof initialState, action: ACTIONTYPE) {
  switch (action.type) {
    case "increment":
      return { count: state.count + action.payload };
    case "decrement":
      return { count: state.count - Number(action.payload) };
    default:
      throw new Error();
  }
}

function Counter() {
  const [state, dispatch] = useReducer(reducer, initialState);
  return (
    <>
      Count: {state.count}
      <button onClick={() => dispatch({ type: "decrement", payload: "5" })}>
        -
      </button>
      <button onClick={() => dispatch({ type: "increment", payload: 5 })}>
        +
      </button>
    </>
  );
}
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L417) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~tsx
import { Reducer } from 'redux';

export function reducer: Reducer<AppState, Action>() {}
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L449) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~tsx
function DelayedEffect(props: { timerMs: number }) {
  const { timerMs } = props;

  useEffect(() => {
    setTimeout(() => {
      /* do stuff */
    }, timerMs);
  }, [timerMs]);
  // better; use the void keyword to make sure you return undefined
  return null;
}
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L473) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~tsx
function Foo() {
  // - If possible, prefer as specific as possible. For example, HTMLDivElement
  //   is better than HTMLElement and way better than Element.
  // - Technical-wise, this returns RefObject<HTMLDivElement>
  const divRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    // Note that ref.current may be null. This is expected, because you may
    // conditionally render the ref-ed element, or you may forget to assign it
    if (!divRef.current) throw Error("divRef is not assigned");

    // Now divRef.current is sure to be HTMLDivElement
    doSomethingWith(divRef.current);
  });

  // Give the ref to an element so React can manage it for you
  return <div ref={divRef}>etc</div>;
}
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L1872) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsx
import React, { Component, ErrorInfo, ReactNode } from "react";

interface Props {
  children?: ReactNode;
}

interface State {
  hasError: boolean;
}

class ErrorBoundary extends Component<Props, State> {
  public state: State = {
    hasError: false
  };

  public static getDerivedStateFromError(_: Error): State {
    // Update state so the next render will show the fallback UI.
    return { hasError: true };
  }

  public componentDidCatch(error: Error, errorInfo: ErrorInfo) {
    console.error("Uncaught error:", error, errorInfo);
  }

  public render() {
    if (this.state.hasError) {
      return <h1>Sorry.. there was an error</h1>;
    }

    return this.props.children;
  }
}

export default ErrorBoundary;

~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L2304) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~json
// inside tsconfig.json
{
  // ...
  "include": [
    "src" // automatically resolves if the path to declaration is src/typedec.d.ts
  ]
  // ...
}
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L2550) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~json
{
  "compilerOptions": {
    "incremental": true,
    "outDir": "build/lib",
    "target": "es5",
    "module": "esnext",
    "lib": ["DOM", "ESNext"],
    "sourceMap": true,
    "importHelpers": true,
    "declaration": true,
    "rootDir": "src",
    "strict": true,
    "noUnusedLocals": true,
    "noUnusedParameters": true,
    "noImplicitReturns": true,
    "noFallthroughCasesInSwitch": true,
    "allowJs": false,
    "jsx": "react",
    "moduleResolution": "node",
    "baseUrl": "src",
    "forceConsistentCasingInFileNames": true,
    "esModuleInterop": true,
    "suppressImplicitAnyIndexErrors": true,
    "allowSyntheticDefaultImports": true,
    "experimentalDecorators": true
  },
  "include": ["src/**/*"],
  "exclude": ["node_modules", "build", "scripts"]
}
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L2602) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~json
{
  "compilerOptions": {
    "paths": {
      "mobx-react": ["../typings/modules/mobx-react"]
    }
  }
}
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L2737) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~json
  "scripts": {
    "lint": "eslint 'src/**/*.ts'"
  },
~~~

Source: [0066-typescript-cheatsheets-react.md](markdown-export/0066-typescript-cheatsheets-react.md#L2779) | Repository: typescript-cheatsheets/react | Repository URL: https://github.com/typescript-cheatsheets/react | Markdown source: README.md | SHA: 752d4d4390f46c915944c8ad5322a994800349c0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~json
{
  "extends": [
    "airbnb",
    "prettier",
    "prettier/react",
    "plugin:prettier/recommended",
    "plugin:jest/recommended",
    "plugin:unicorn/recommended"
  ],
  "plugins": ["prettier", "jest", "unicorn"],
  "parserOptions": {
    "sourceType": "module",
    "ecmaFeatures": {
      "jsx": true
    }
  },
  "env": {
    "es6": true,
    "browser": true,
    "jest": true
  },
  "settings": {
    "import/resolver": {
      "node": {
        "extensions": [".js", ".jsx", ".ts", ".tsx"]
      }
    }
  },
  "overrides": [
    {
      "files": ["**/*.ts", "**/*.tsx"],
      "parser": "typescript-eslint-parser",
      "rules": {
        "no-undef": "off"
      }
    }
  ]
}
~~~

Source: [0068-jestjs-jest.md](markdown-export/0068-jestjs-jest.md#L96) | Repository: jestjs/jest | Repository URL: https://github.com/jestjs/jest | Markdown source: README.md | SHA: ffd0e2a53503522a61f12c45eb5bb902cac4667a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~json
{
  "scripts": {
    "test": "jest"
  }
}
~~~

Source: [0068-jestjs-jest.md](markdown-export/0068-jestjs-jest.md#L208) | Repository: jestjs/jest | Repository URL: https://github.com/jestjs/jest | Markdown source: README.md | SHA: ffd0e2a53503522a61f12c45eb5bb902cac4667a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~diff
// babel.config.js
module.exports = {
  presets: [
    ['@babel/preset-env', {targets: {node: 'current'}}],
+    '@babel/preset-typescript',
  ],
};
~~~

Source: [0068-jestjs-jest.md](markdown-export/0068-jestjs-jest.md#L236) | Repository: jestjs/jest | Repository URL: https://github.com/jestjs/jest | Markdown source: README.md | SHA: ffd0e2a53503522a61f12c45eb5bb902cac4667a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~md
[![tested with jest](https://img.shields.io/badge/tested_with-jest-99424f.svg?logo=jest)](https://github.com/jestjs/jest)
[![jest tested](https://img.shields.io/badge/Jest-tested-eee.svg?logo=jest&labelColor=99424f)](https://github.com/jestjs/jest)
[![jest](https://jestjs.io/img/jest-badge.svg)](https://github.com/jestjs/jest)
~~~

Source: [0069-labmlai-annotated_deep_learning_paper_implementations.md](markdown-export/0069-labmlai-annotated_deep_learning_paper_implementations.md#L179) | Repository: labmlai/annotated_deep_learning_paper_implementations | Repository URL: https://github.com/labmlai/annotated_deep_learning_paper_implementations | Markdown source: readme.md | SHA: c0d17686eba623dea36cfb2aeba5372297ce164f | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bibtex
@misc{labml,
 author = {Varuna Jayasiri, Nipun Wijerathne},
 title = {labml.ai Annotated Paper Implementations},
 year = {2020},
 url = {https://nn.labml.ai/},
}
~~~

Source: [0074-jesseduffield-lazygit.md](markdown-export/0074-jesseduffield-lazygit.md#L392) | Repository: jesseduffield/lazygit | Repository URL: https://github.com/jesseduffield/lazygit | Markdown source: README.md | SHA: adf754e697e7a47f091b3e08eb04f674e77c3794 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~powershell
winget install -e --id=JesseDuffield.lazygit
~~~

Source: [0082-nwjs-nw.js.md](markdown-export/0082-nwjs-nw.js.md#L46) | Repository: nwjs/nw.js | Repository URL: https://github.com/nwjs/nw.js | Markdown source: README.md | SHA: e37e44176ea6956c6c1b13665517a0778439eb59 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~html
<!DOCTYPE html>
<html>
  <head>
    <title>Hello World!</title>
  </head>
  <body>
    <h1>Hello World!</h1>
    We are using node.js <script>document.write(process.version)</script>.
  </body>
</html>
~~~

Source: [0082-nwjs-nw.js.md](markdown-export/0082-nwjs-nw.js.md#L61) | Repository: nwjs/nw.js | Repository URL: https://github.com/nwjs/nw.js | Markdown source: README.md | SHA: e37e44176ea6956c6c1b13665517a0778439eb59 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~json
{
  "name": "nw-demo",
  "version": "0.0.1",
  "main": "index.html"
}
~~~

Source: [0082-nwjs-nw.js.md](markdown-export/0082-nwjs-nw.js.md#L109) | Repository: nwjs/nw.js | Repository URL: https://github.com/nwjs/nw.js | Markdown source: README.md | SHA: e37e44176ea6956c6c1b13665517a0778439eb59 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~console
$ curl -O https://dl.nwjs.io/vx.y.z/SHASUMS256.txt
~~~

Source: [0082-nwjs-nw.js.md](markdown-export/0082-nwjs-nw.js.md#L116) | Repository: nwjs/nw.js | Repository URL: https://github.com/nwjs/nw.js | Markdown source: README.md | SHA: e37e44176ea6956c6c1b13665517a0778439eb59 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~console
$ grep nwjs-vx.y.z.tar.gz SHASUMS256.txt | sha256sum -c -
~~~

Source: [0082-nwjs-nw.js.md](markdown-export/0082-nwjs-nw.js.md#L128) | Repository: nwjs/nw.js | Repository URL: https://github.com/nwjs/nw.js | Markdown source: README.md | SHA: e37e44176ea6956c6c1b13665517a0778439eb59 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~console
$ gpg --keyserver pool.sks-keyservers.net --recv-keys 78680FA9E21BB40A
~~~

Source: [0082-nwjs-nw.js.md](markdown-export/0082-nwjs-nw.js.md#L137) | Repository: nwjs/nw.js | Repository URL: https://github.com/nwjs/nw.js | Markdown source: README.md | SHA: e37e44176ea6956c6c1b13665517a0778439eb59 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~console
$ curl -O https://dl.nwjs.io/vx.y.z/SHASUMS256.txt.asc
~~~

Source: [0083-styled-components-styled-components.md](markdown-export/0083-styled-components-styled-components.md#L27) | Repository: styled-components/styled-components | Repository URL: https://github.com/styled-components/styled-components | Markdown source: README.md | SHA: 862670c597d7bb8aa6c0984ec6d554ee1275e0a2 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsx
const Button = styled.button`
  color: grey;
`;
~~~

Source: [0083-styled-components-styled-components.md](markdown-export/0083-styled-components-styled-components.md#L35) | Repository: styled-components/styled-components | Repository URL: https://github.com/styled-components/styled-components | Markdown source: README.md | SHA: 862670c597d7bb8aa6c0984ec6d554ee1275e0a2 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsx
const Button = styled.button({
  color: 'grey',
});
~~~

Source: [0083-styled-components-styled-components.md](markdown-export/0083-styled-components-styled-components.md#L43) | Repository: styled-components/styled-components | Repository URL: https://github.com/styled-components/styled-components | Markdown source: README.md | SHA: 862670c597d7bb8aa6c0984ec6d554ee1275e0a2 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsx
const Button = styled.button`
  color: grey;
`;
~~~

Source: [0083-styled-components-styled-components.md](markdown-export/0083-styled-components-styled-components.md#L71) | Repository: styled-components/styled-components | Repository URL: https://github.com/styled-components/styled-components | Markdown source: README.md | SHA: 862670c597d7bb8aa6c0984ec6d554ee1275e0a2 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsx
import React from 'react';

import styled from 'styled-components';

// Create a <Title> react component that renders an <h1> which is
// centered, palevioletred and sized at 1.5em
const Title = styled.h1`
  font-size: 1.5em;
  text-align: center;
  color: palevioletred;
`;

// Create a <Wrapper> react component that renders a <section> with
// some padding and a papayawhip background
const Wrapper = styled.section`
  padding: 4em;
  background: papayawhip;
`;

function MyUI() {
  return (
    // Use them like any other React component – except they're styled!
    <Wrapper>
      <Title>Hello World, this is my first styled component!</Title>
    </Wrapper>
  );
}
~~~

Source: [0083-styled-components-styled-components.md](markdown-export/0083-styled-components-styled-components.md#L137) | Repository: styled-components/styled-components | Repository URL: https://github.com/styled-components/styled-components | Markdown source: README.md | SHA: 862670c597d7bb8aa6c0984ec6d554ee1275e0a2 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~md
[![style: styled-components](https://img.shields.io/badge/style-%F0%9F%92%85%20styled--components-orange.svg?colorB=daa357&colorA=db748e)](https://github.com/styled-components/styled-components)
~~~

Source: [0084-pmndrs-zustand.md](markdown-export/0084-pmndrs-zustand.md#L27) | Repository: pmndrs/zustand | Repository URL: https://github.com/pmndrs/zustand | Markdown source: readme.md | SHA: fd94573108450e985944484413045f1acc2be99a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsx
import { create } from 'zustand'

const useBearStore = create((set) => ({
  bears: 0,
  increasePopulation: () => set((state) => ({ bears: state.bears + 1 })),
  removeAllBears: () => set({ bears: 0 }),
}))
~~~

Source: [0084-pmndrs-zustand.md](markdown-export/0084-pmndrs-zustand.md#L41) | Repository: pmndrs/zustand | Repository URL: https://github.com/pmndrs/zustand | Markdown source: readme.md | SHA: fd94573108450e985944484413045f1acc2be99a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsx
function BearCounter() {
  const bears = useBearStore((state) => state.bears)
  return <h1>{bears} around here ...</h1>
}

function Controls() {
  const increasePopulation = useBearStore((state) => state.increasePopulation)
  return <button onClick={increasePopulation}>one up</button>
}
~~~

Source: [0084-pmndrs-zustand.md](markdown-export/0084-pmndrs-zustand.md#L74) | Repository: pmndrs/zustand | Repository URL: https://github.com/pmndrs/zustand | Markdown source: readme.md | SHA: fd94573108450e985944484413045f1acc2be99a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsx
const state = useBearStore()
~~~

Source: [0084-pmndrs-zustand.md](markdown-export/0084-pmndrs-zustand.md#L82) | Repository: pmndrs/zustand | Repository URL: https://github.com/pmndrs/zustand | Markdown source: readme.md | SHA: fd94573108450e985944484413045f1acc2be99a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsx
const nuts = useBearStore((state) => state.nuts)
const honey = useBearStore((state) => state.honey)
~~~

Source: [0093-chubin-cheat.sh.md](markdown-export/0093-chubin-cheat.sh.md#L136) | Repository: chubin/cheat.sh | Repository URL: https://github.com/chubin/cheat.sh | Markdown source: README.md | SHA: b173ed1f44b756f92b7f6501340febdb6aaa7cdd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~lua
    $ curl cht.sh/lua/table+keys
    -- lua: retrieve list of keys in a table

    local keyset={}
    local n=0

    for k,v in pairs(tab) do
      n=n+1
      keyset[n]=k
    end

    --[[
       [ Note that you cannot guarantee any order in keyset. If you want the
       [ keys in sorted order, then sort keyset with table.sort(keyset).
       [ 
       [ [lhf] [so/q/12674345] [cc by-sa 3.0]
       ]]

~~~

Source: [0093-chubin-cheat.sh.md](markdown-export/0093-chubin-cheat.sh.md#L159) | Repository: chubin/cheat.sh | Repository URL: https://github.com/chubin/cheat.sh | Markdown source: README.md | SHA: b173ed1f44b756f92b7f6501340febdb6aaa7cdd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~lua
    $ curl cht.sh/lua/table+keys\?Q
    local keyset={}
    local n=0

    for k,v in pairs(tab) do
      n=n+1
      keyset[n]=k
    end
~~~

Source: [0093-chubin-cheat.sh.md](markdown-export/0093-chubin-cheat.sh.md#L345) | Repository: chubin/cheat.sh | Repository URL: https://github.com/chubin/cheat.sh | Markdown source: README.md | SHA: b173ed1f44b756f92b7f6501340febdb6aaa7cdd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~zsh
    curl https://cheat.sh/:zsh > ~/.zsh.d/_cht
    echo 'fpath=(~/.zsh.d/ $fpath)' >> ~/.zshrc
    # Open a new shell to load the plugin
~~~

Source: [0093-chubin-cheat.sh.md](markdown-export/0093-chubin-cheat.sh.md#L449) | Repository: chubin/cheat.sh | Repository URL: https://github.com/chubin/cheat.sh | Markdown source: README.md | SHA: b173ed1f44b756f92b7f6501340febdb6aaa7cdd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~batch
scoop install cht
~~~

Source: [0093-chubin-cheat.sh.md](markdown-export/0093-chubin-cheat.sh.md#L517) | Repository: chubin/cheat.sh | Repository URL: https://github.com/chubin/cheat.sh | Markdown source: README.md | SHA: b173ed1f44b756f92b7f6501340febdb6aaa7cdd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vim
" some configuration above ...

let mapleader=" "

call vundle#begin()
Bundle 'gmarik/vundle'
Bundle 'scrooloose/syntastic'
Bundle 'dbeniamine/cheat.sh-vim'
call vundle#end()

let g:syntastic_javascript_checkers = [ 'jshint' ]
let g:syntastic_ocaml_checkers = ['merlin']
let g:syntastic_python_checkers = ['pylint']
let g:syntastic_shell_checkers = ['shellcheck']

" some configuration below ...
~~~

Source: [0094-tabler-tabler.md](markdown-export/0094-tabler-tabler.md#L157) | Repository: tabler/tabler | Repository URL: https://github.com/tabler/tabler | Markdown source: README.md | SHA: 8f8ef093dcee29381e74dd29e59cdf7e57400f26 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~html
<script src="https://cdn.jsdelivr.net/npm/@tabler/core@latest/dist/js/tabler.min.js"></script>
~~~

Source: [0094-tabler-tabler.md](markdown-export/0094-tabler-tabler.md#L163) | Repository: tabler/tabler | Repository URL: https://github.com/tabler/tabler | Markdown source: README.md | SHA: 8f8ef093dcee29381e74dd29e59cdf7e57400f26 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~html
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/@tabler/core@latest/dist/css/tabler.min.css">
~~~

Source: [0095-psf-black.md](markdown-export/0095-psf-black.md#L177) | Repository: psf/black | Repository URL: https://github.com/psf/black | Markdown source: README.md | SHA: fb8170b626ae0e329ab4a6321e2f7f5eacd365a3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~md
[![Code style: black](https://img.shields.io/badge/code%20style-black-000000.svg)](https://github.com/psf/black)
~~~

Source: [0102-psf-black.md](markdown-export/0102-psf-black.md#L177) | Repository: psf/black | Repository URL: https://github.com/psf/black | Markdown source: README.md | SHA: fb8170b626ae0e329ab4a6321e2f7f5eacd365a3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~md
[![Code style: black](https://img.shields.io/badge/code%20style-black-000000.svg)](https://github.com/psf/black)
~~~

Source: [0103-phaserjs-phaser.md](markdown-export/0103-phaserjs-phaser.md#L81) | Repository: phaserjs/phaser | Repository URL: https://github.com/phaserjs/phaser | Markdown source: README.md | SHA: d32a1c9e272ed62f34df0b137efd8c28abc2bafc | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~html
<script src="//cdn.jsdelivr.net/npm/phaser@3.70.0/dist/phaser.js"></script>
~~~

Source: [0103-phaserjs-phaser.md](markdown-export/0103-phaserjs-phaser.md#L87) | Repository: phaserjs/phaser | Repository URL: https://github.com/phaserjs/phaser | Markdown source: README.md | SHA: d32a1c9e272ed62f34df0b137efd8c28abc2bafc | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~html
<script src="//cdn.jsdelivr.net/npm/phaser@3.70.0/dist/phaser.min.js"></script>
~~~

Source: [0103-phaserjs-phaser.md](markdown-export/0103-phaserjs-phaser.md#L103) | Repository: phaserjs/phaser | Repository URL: https://github.com/phaserjs/phaser | Markdown source: README.md | SHA: d32a1c9e272ed62f34df0b137efd8c28abc2bafc | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~json
"lib": ["es6", "dom", "dom.iterable", "scripthost"],
"typeRoots": ["./node_modules/phaser/types"],
"types": ["Phaser"]
~~~

Source: [0108-pyenv-pyenv.md](markdown-export/0108-pyenv-pyenv.md#L234) | Repository: pyenv/pyenv | Repository URL: https://github.com/pyenv/pyenv | Markdown source: README.md | SHA: 1513c83f978dc28efa537b2651b8f7ab00050c17 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~fish
alias brew="env PATH=(string replace (pyenv root)/shims '' \"\$PATH\") brew"
~~~

Source: [0108-pyenv-pyenv.md](markdown-export/0108-pyenv-pyenv.md#L327) | Repository: pyenv/pyenv | Repository URL: https://github.com/pyenv/pyenv | Markdown source: README.md | SHA: 1513c83f978dc28efa537b2651b8f7ab00050c17 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~zsh
echo 'export PYENV_ROOT="$HOME/.pyenv"' >> ~/.zshrc
echo '[[ -d $PYENV_ROOT/bin ]] && export PATH="$PYENV_ROOT/bin:$PATH"' >> ~/.zshrc
echo 'eval "$(pyenv init -)"' >> ~/.zshrc
~~~

Source: [0108-pyenv-pyenv.md](markdown-export/0108-pyenv-pyenv.md#L339) | Repository: pyenv/pyenv | Repository URL: https://github.com/pyenv/pyenv | Markdown source: README.md | SHA: 1513c83f978dc28efa537b2651b8f7ab00050c17 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~fish
set -Ux PYENV_ROOT $HOME/.pyenv
fish_add_path $PYENV_ROOT/bin
~~~

Source: [0108-pyenv-pyenv.md](markdown-export/0108-pyenv-pyenv.md#L346) | Repository: pyenv/pyenv | Repository URL: https://github.com/pyenv/pyenv | Markdown source: README.md | SHA: 1513c83f978dc28efa537b2651b8f7ab00050c17 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~fish
set -Ux PYENV_ROOT $HOME/.pyenv
set -U fish_user_paths $PYENV_ROOT/bin $fish_user_paths
~~~

Source: [0108-pyenv-pyenv.md](markdown-export/0108-pyenv-pyenv.md#L353) | Repository: pyenv/pyenv | Repository URL: https://github.com/pyenv/pyenv | Markdown source: README.md | SHA: 1513c83f978dc28efa537b2651b8f7ab00050c17 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~fish
pyenv init - | source
~~~

Source: [0111-geekan-MetaGPT.md](markdown-export/0111-geekan-MetaGPT.md#L150) | Repository: geekan/MetaGPT | Repository URL: https://github.com/geekan/MetaGPT | Markdown source: README.md | SHA: 90c586068a675be4f3eb8094961d2e356bd5a764 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bibtex
@misc{hong2023metagpt,
      title={MetaGPT: Meta Programming for A Multi-Agent Collaborative Framework}, 
      author={Sirui Hong and Mingchen Zhuge and Jonathan Chen and Xiawu Zheng and Yuheng Cheng and Ceyao Zhang and Jinlin Wang and Zili Wang and Steven Ka Shing Yau and Zijuan Lin and Liyang Zhou and Chenyu Ran and Lingfeng Xiao and Chenglin Wu and Jürgen Schmidhuber},
      year={2023},
      eprint={2308.00352},
      archivePrefix={arXiv},
      primaryClass={cs.AI}
}
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L47) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ruby
pod 'AFNetworking', '~> 4.0'
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L55) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~swift
dependencies: [
    .package(url: "https://github.com/AFNetworking/AFNetworking.git", .upToNextMajor(from: "4.0.0"))
]
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L67) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ogdl
github "AFNetworking/AFNetworking" ~> 4.0
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L121) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objective-c
NSURLSessionConfiguration *configuration = [NSURLSessionConfiguration defaultSessionConfiguration];
AFURLSessionManager *manager = [[AFURLSessionManager alloc] initWithSessionConfiguration:configuration];

NSURL *URL = [NSURL URLWithString:@"http://example.com/download.zip"];
NSURLRequest *request = [NSURLRequest requestWithURL:URL];

NSURLSessionDownloadTask *downloadTask = [manager downloadTaskWithRequest:request progress:nil destination:^NSURL *(NSURL *targetPath, NSURLResponse *response) {
    NSURL *documentsDirectoryURL = [[NSFileManager defaultManager] URLForDirectory:NSDocumentDirectory inDomain:NSUserDomainMask appropriateForURL:nil create:NO error:nil];
    return [documentsDirectoryURL URLByAppendingPathComponent:[response suggestedFilename]];
} completionHandler:^(NSURLResponse *response, NSURL *filePath, NSError *error) {
    NSLog(@"File downloaded to: %@", filePath);
}];
[downloadTask resume];
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L139) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objective-c
NSURLSessionConfiguration *configuration = [NSURLSessionConfiguration defaultSessionConfiguration];
AFURLSessionManager *manager = [[AFURLSessionManager alloc] initWithSessionConfiguration:configuration];

NSURL *URL = [NSURL URLWithString:@"http://example.com/upload"];
NSURLRequest *request = [NSURLRequest requestWithURL:URL];

NSURL *filePath = [NSURL fileURLWithPath:@"file://path/to/image.png"];
NSURLSessionUploadTask *uploadTask = [manager uploadTaskWithRequest:request fromFile:filePath progress:nil completionHandler:^(NSURLResponse *response, id responseObject, NSError *error) {
    if (error) {
        NSLog(@"Error: %@", error);
    } else {
        NSLog(@"Success: %@ %@", response, responseObject);
    }
}];
[uploadTask resume];
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L159) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objective-c
NSMutableURLRequest *request = [[AFHTTPRequestSerializer serializer] multipartFormRequestWithMethod:@"POST" URLString:@"http://example.com/upload" parameters:nil constructingBodyWithBlock:^(id<AFMultipartFormData> formData) {
        [formData appendPartWithFileURL:[NSURL fileURLWithPath:@"file://path/to/image.jpg"] name:@"file" fileName:@"filename.jpg" mimeType:@"image/jpeg" error:nil];
    } error:nil];

AFURLSessionManager *manager = [[AFURLSessionManager alloc] initWithSessionConfiguration:[NSURLSessionConfiguration defaultSessionConfiguration]];

NSURLSessionUploadTask *uploadTask;
uploadTask = [manager
              uploadTaskWithStreamedRequest:request
              progress:^(NSProgress * _Nonnull uploadProgress) {
                  // This is not called back on the main queue.
                  // You are responsible for dispatching to the main queue for UI updates
                  dispatch_async(dispatch_get_main_queue(), ^{
                      //Update the progress view
                      [progressView setProgress:uploadProgress.fractionCompleted];
                  });
              }
              completionHandler:^(NSURLResponse * _Nonnull response, id  _Nullable responseObject, NSError * _Nullable error) {
                  if (error) {
                      NSLog(@"Error: %@", error);
                  } else {
                      NSLog(@"%@ %@", response, responseObject);
                  }
              }];

[uploadTask resume];
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L190) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objective-c
NSURLSessionConfiguration *configuration = [NSURLSessionConfiguration defaultSessionConfiguration];
AFURLSessionManager *manager = [[AFURLSessionManager alloc] initWithSessionConfiguration:configuration];

NSURL *URL = [NSURL URLWithString:@"http://httpbin.org/get"];
NSURLRequest *request = [NSURLRequest requestWithURL:URL];

NSURLSessionDataTask *dataTask = [manager dataTaskWithRequest:request completionHandler:^(NSURLResponse *response, id responseObject, NSError *error) {
    if (error) {
        NSLog(@"Error: %@", error);
    } else {
        NSLog(@"%@ %@", response, responseObject);
    }
}];
[dataTask resume];
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L213) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objective-c
NSString *URLString = @"http://example.com";
NSDictionary *parameters = @{@"foo": @"bar", @"baz": @[@1, @2, @3]};
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L220) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objective-c
[[AFHTTPRequestSerializer serializer] requestWithMethod:@"GET" URLString:URLString parameters:parameters error:nil];
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L228) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objective-c
[[AFHTTPRequestSerializer serializer] requestWithMethod:@"POST" URLString:URLString parameters:parameters error:nil];
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L239) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objective-c
[[AFJSONRequestSerializer serializer] requestWithMethod:@"POST" URLString:URLString parameters:parameters error:nil];
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L265) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objective-c
[[AFNetworkReachabilityManager sharedManager] setReachabilityStatusChangeBlock:^(AFNetworkReachabilityStatus status) {
    NSLog(@"Reachability: %@", AFStringFromNetworkReachabilityStatus(status));
}];

[[AFNetworkReachabilityManager sharedManager] startMonitoring];
~~~

Source: [0114-AFNetworking-AFNetworking.md](markdown-export/0114-AFNetworking-AFNetworking.md#L283) | Repository: AFNetworking/AFNetworking | Repository URL: https://github.com/AFNetworking/AFNetworking | Markdown source: README.md | SHA: 129577d6bef61854f36cf3af78648e02aef03566 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objective-c
AFHTTPSessionManager *manager = [AFHTTPSessionManager manager];
manager.securityPolicy.allowInvalidCertificates = YES; // not recommended for production
~~~

Source: [0118-fxsjy-jieba.md](markdown-export/0118-fxsjy-jieba.md#L125) | Repository: fxsjy/jieba | Repository URL: https://github.com/fxsjy/jieba | Markdown source: README.md | SHA: ee2ed8aac14264134918eb5abebdd811a6bd63ca | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~pycon
>>> print('/'.join(jieba.cut('如果放到post中将出错。', HMM=False)))
如果/放到/post/中将/出错/。
>>> jieba.suggest_freq(('中', '将'), True)
494
>>> print('/'.join(jieba.cut('如果放到post中将出错。', HMM=False)))
如果/放到/post/中/将/出错/。
>>> print('/'.join(jieba.cut('「台中」正确应该不会被切开', HMM=False)))
「/台/中/」/正确/应该/不会/被/切开
>>> jieba.suggest_freq('台中', True)
69
>>> print('/'.join(jieba.cut('「台中」正确应该不会被切开', HMM=False)))
「/台中/」/正确/应该/不会/被/切开
~~~

Source: [0118-fxsjy-jieba.md](markdown-export/0118-fxsjy-jieba.md#L199) | Repository: fxsjy/jieba | Repository URL: https://github.com/fxsjy/jieba | Markdown source: README.md | SHA: ee2ed8aac14264134918eb5abebdd811a6bd63ca | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~pycon
>>> import jieba
>>> import jieba.posseg as pseg
>>> words = pseg.cut("我爱北京天安门") #jieba默认模式
>>> jieba.enable_paddle() #启动paddle模式。 0.40版之后开始支持，早期版本不支持
>>> words = pseg.cut("我爱北京天安门",use_paddle=True) #paddle模式
>>> for word, flag in words:
...    print('%s %s' % (word, flag))
...
我 r
爱 v
北京 ns
天安门 ns
~~~

Source: [0118-fxsjy-jieba.md](markdown-export/0118-fxsjy-jieba.md#L603) | Repository: fxsjy/jieba | Repository URL: https://github.com/fxsjy/jieba | Markdown source: README.md | SHA: ee2ed8aac14264134918eb5abebdd811a6bd63ca | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~pycon
>>> print('/'.join(jieba.cut('如果放到post中将出错。', HMM=False)))
如果/放到/post/中将/出错/。
>>> jieba.suggest_freq(('中', '将'), True)
494
>>> print('/'.join(jieba.cut('如果放到post中将出错。', HMM=False)))
如果/放到/post/中/将/出错/。
>>> print('/'.join(jieba.cut('「台中」正确应该不会被切开', HMM=False)))
「/台/中/」/正确/应该/不会/被/切开
>>> jieba.suggest_freq('台中', True)
69
>>> print('/'.join(jieba.cut('「台中」正确应该不会被切开', HMM=False)))
「/台中/」/正确/应该/不会/被/切开
~~~

Source: [0118-fxsjy-jieba.md](markdown-export/0118-fxsjy-jieba.md#L659) | Repository: fxsjy/jieba | Repository URL: https://github.com/fxsjy/jieba | Markdown source: README.md | SHA: ee2ed8aac14264134918eb5abebdd811a6bd63ca | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~pycon
>>> import jieba.posseg as pseg
>>> words = pseg.cut("我爱北京天安门")
>>> for w in words:
...    print('%s %s' % (w.word, w.flag))
...
我 r
爱 v
北京 ns
天安门 ns
~~~

Source: [0122-pocketbase-pocketbase.md](markdown-export/0122-pocketbase-pocketbase.md#L47) | Repository: pocketbase/pocketbase | Repository URL: https://github.com/pocketbase/pocketbase | Markdown source: README.md | SHA: c2232de5f21905a06edd0048a19a9e090fda989c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~go
package main

import (
    "log"
    "net/http"

    "github.com/labstack/echo/v5"
    "github.com/pocketbase/pocketbase"
    "github.com/pocketbase/pocketbase/apis"
    "github.com/pocketbase/pocketbase/core"
)

func main() {
    app := pocketbase.New()

    app.OnBeforeServe().Add(func(e *core.ServeEvent) error {
        // add new "GET /hello" route to the app router (echo)
        e.Router.AddRoute(echo.Route{
            Method: http.MethodGet,
            Path:   "/hello",
            Handler: func(c echo.Context) error {
                return c.String(200, "Hello world!")
            },
            Middlewares: []echo.MiddlewareFunc{
                apis.ActivityLogger(app),
            },
        })

        return nil
    })

    if err := app.Start(); err != nil {
        log.Fatal(err)
    }
}
~~~

Source: [0125-files-community-Files.md](markdown-export/0125-files-community-Files.md#L30) | Repository: files-community/Files | Repository URL: https://github.com/files-community/Files | Markdown source: README.md | SHA: e25fb55160ed9b12bf67da236e1c91b516607eba | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps
git clone https://github.com/files-community/Files
~~~

Source: [0127-ccxt-ccxt.md](markdown-export/0127-ccxt-ccxt.md#L258) | Repository: ccxt/ccxt | Repository URL: https://github.com/ccxt/ccxt | Markdown source: README.md | SHA: 115701002520b29de6bb7b7aba0aeac90ef11f07 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~PHP
include "ccxt.php";
var_dump (\ccxt\Exchange::$exchanges); // print a list of all available exchange classes
~~~

Source: [0127-ccxt-ccxt.md](markdown-export/0127-ccxt-ccxt.md#L268) | Repository: ccxt/ccxt | Repository URL: https://github.com/ccxt/ccxt | Markdown source: README.md | SHA: 115701002520b29de6bb7b7aba0aeac90ef11f07 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c#
using ccxt;
Console.WriteLine(ccxt.Exchanges) // check this later
~~~

Source: [0127-ccxt-ccxt.md](markdown-export/0127-ccxt-ccxt.md#L444) | Repository: ccxt/ccxt | Repository URL: https://github.com/ccxt/ccxt | Markdown source: README.md | SHA: 115701002520b29de6bb7b7aba0aeac90ef11f07 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~PHP
include 'ccxt.php';

$poloniex = new \ccxt\poloniex ();
$bittrex  = new \ccxt\bittrex  (array ('verbose' => true));
$quoinex  = new \ccxt\quoinex   ();
$zaif     = new \ccxt\zaif     (array (
    'apiKey' => 'YOUR_PUBLIC_API_KEY',
    'secret' => 'YOUR_SECRET_PRIVATE_KEY',
));
$hitbtc   = new \ccxt\hitbtc   (array (
    'apiKey' => 'YOUR_PUBLIC_API_KEY',
    'secret' => 'YOUR_SECRET_PRIVATE_KEY',
));

$exchange_id = 'binance';
$exchange_class = "\\ccxt\\$exchange_id";
$exchange = new $exchange_class (array (
    'apiKey' => 'YOUR_API_KEY',
    'secret' => 'YOUR_SECRET',
));

$poloniex_markets = $poloniex->load_markets ();

var_dump ($poloniex_markets);
var_dump ($bittrex->load_markets ());
var_dump ($quoinex->load_markets ());

var_dump ($poloniex->fetch_order_book ($poloniex->symbols[0]));
var_dump ($bittrex->fetch_trades ('BTC/USD'));
var_dump ($quoinex->fetch_ticker ('ETH/EUR'));
var_dump ($zaif->fetch_ticker ('BTC/JPY'));

var_dump ($zaif->fetch_balance ());

// sell 1 BTC/JPY for market price, you pay ¥ and receive ฿ immediately
var_dump ($zaif->id, $zaif->create_market_sell_order ('BTC/JPY', 1));

// buy BTC/JPY, you receive ฿1 for ¥285000 when the order closes
var_dump ($zaif->id, $zaif->create_limit_buy_order ('BTC/JPY', 1, 285000));

// set a custom user-defined id to your order
$hitbtc->create_order ('BTC/USD', 'limit', 'buy', 1, 3000, array ('clientOrderId' => '123'));
~~~

Source: [0127-ccxt-ccxt.md](markdown-export/0127-ccxt-ccxt.md#L491) | Repository: ccxt/ccxt | Repository URL: https://github.com/ccxt/ccxt | Markdown source: README.md | SHA: 115701002520b29de6bb7b7aba0aeac90ef11f07 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~C#
using ccxt; // importing ccxt
namespace Project;
class Project {
    public async static Task CreateOrder() {
        var exchange = new Binance();
        exchange.apiKey = "my api key";
        exchange.secret = "my secret";
        // always use the capitalized method (CreateOrder instead of createOrder)
        var order = await exchange.CreateOrder("BTC/USDT", "limit", "buy", 1, 50);
        Console.WriteLine("Placed Order, order id: " + order.id);
    }
}
~~~

Source: [0131-Chanzhaoyu-chatgpt-web.md](markdown-export/0131-Chanzhaoyu-chatgpt-web.md#L202) | Repository: Chanzhaoyu/chatgpt-web | Repository URL: https://github.com/Chanzhaoyu/chatgpt-web | Markdown source: README.md | SHA: ac5999f8a92bd9f33449090e59510cec0cd16597 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yml
version: '3'

services:
  app:
    image: chenzhaoyu94/chatgpt-web # always use latest, pull the tag image again to update
    ports:
      - 127.0.0.1:3002:3002
    environment:
      # choose one
      OPENAI_API_KEY: sk-xxx
      # choose one
      OPENAI_ACCESS_TOKEN: xxx
      # API interface address, optional, available when OPENAI_API_KEY is set
      OPENAI_API_BASE_URL: xxx
      # API model, optional, available when OPENAI_API_KEY is set, https://platform.openai.com/docs/models
      # gpt-4, gpt-4-turbo-preview, gpt-4-0125-preview, gpt-4-1106-preview, gpt-4-0314, gpt-4-0613, gpt-4-32k, gpt-4-32k-0314, gpt-4-32k-0613, gpt-3.5-turbo-16k, gpt-3.5-turbo-16k-0613, gpt-3.5-turbo, gpt-3.5-turbo-0301, gpt-3.5-turbo-0613, text-davinci-003, text-davinci-002, code-davinci-002
      OPENAI_API_MODEL: xxx
      # reverse proxy, optional
      API_REVERSE_PROXY: xxx
      # access permission key, optional
      AUTH_SECRET_KEY: xxx
      # maximum number of requests per hour, optional, unlimited by default
      MAX_REQUEST_PER_HOUR: 0
      # timeout, unit milliseconds, optional
      TIMEOUT_MS: 60000
      # Socks proxy, optional, take effect with SOCKS_PROXY_PORT
      SOCKS_PROXY_HOST: xxx
      # Socks proxy port, optional, take effect with SOCKS_PROXY_HOST
      SOCKS_PROXY_PORT: xxx
      # HTTPS proxy, optional, support http,https,socks5
      HTTPS_PROXY: http://xxx:7890
~~~

Source: [0135-standard-standard.md](markdown-export/0135-standard-standard.md#L127) | Repository: standard/standard | Repository URL: https://github.com/standard/standard | Markdown source: README.md | SHA: dbef705c6dcef745943428743bf9f1ff38d6e078 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~json
{
  "name": "my-cool-package",
  "devDependencies": {
    "standard": "*"
  },
  "scripts": {
    "test": "standard && node my-tests.js"
  }
}
~~~

Source: [0135-standard-standard.md](markdown-export/0135-standard-standard.md#L275) | Repository: standard/standard | Repository URL: https://github.com/standard/standard | Markdown source: README.md | SHA: dbef705c6dcef745943428743bf9f1ff38d6e078 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vim
let g:ale_linters = {
\   'javascript': ['standard'],
\}
let g:ale_fixers = {'javascript': ['standard']}
~~~

Source: [0135-standard-standard.md](markdown-export/0135-standard-standard.md#L283) | Repository: standard/standard | Repository URL: https://github.com/standard/standard | Markdown source: README.md | SHA: dbef705c6dcef745943428743bf9f1ff38d6e078 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vim
let g:ale_lint_on_save = 1
let g:ale_fix_on_save = 1
~~~

Source: [0135-standard-standard.md](markdown-export/0135-standard-standard.md#L325) | Repository: standard/standard | Repository URL: https://github.com/standard/standard | Markdown source: README.md | SHA: dbef705c6dcef745943428743bf9f1ff38d6e078 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~md
[![JavaScript Style Guide](https://cdn.rawgit.com/standard/standard/master/badge.svg)](https://github.com/standard/standard)
~~~

Source: [0135-standard-standard.md](markdown-export/0135-standard-standard.md#L331) | Repository: standard/standard | Repository URL: https://github.com/standard/standard | Markdown source: README.md | SHA: dbef705c6dcef745943428743bf9f1ff38d6e078 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~md
[![JavaScript Style Guide](https://img.shields.io/badge/code_style-standard-brightgreen.svg)](https://standardjs.com)
~~~

Source: [0135-standard-standard.md](markdown-export/0135-standard-standard.md#L700) | Repository: standard/standard | Repository URL: https://github.com/standard/standard | Markdown source: README.md | SHA: dbef705c6dcef745943428743bf9f1ff38d6e078 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yaml
  - repo: https://github.com/standard/standard
    rev: master
    hooks:
      - id: standard
~~~

Source: [0135-standard-standard.md](markdown-export/0135-standard-standard.md#L708) | Repository: standard/standard | Repository URL: https://github.com/standard/standard | Markdown source: README.md | SHA: dbef705c6dcef745943428743bf9f1ff38d6e078 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yaml
  - repo: https://github.com/pre-commit/mirrors-eslint
    rev: master
    hooks:
      - id: eslint
        files: \.[jt]sx?$  # *.js, *.jsx, *.ts and *.tsx
        types: [file]
        additional_dependencies:
          - eslint@latest
          - eslint-config-standard@latest
          # and whatever other plugins...
~~~

Source: [0137-facebookresearch-fairseq.md](markdown-export/0137-facebookresearch-fairseq.md#L235) | Repository: facebookresearch/fairseq | Repository URL: https://github.com/facebookresearch/fairseq | Markdown source: README.md | SHA: 1150c66cbeaa92aaa3a062b91369914a8a191306 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bibtex
@inproceedings{ott2019fairseq,
  title = {fairseq: A Fast, Extensible Toolkit for Sequence Modeling},
  author = {Myle Ott and Sergey Edunov and Alexei Baevski and Angela Fan and Sam Gross and Nathan Ng and David Grangier and Michael Auli},
  booktitle = {Proceedings of NAACL-HLT 2019: Demonstrations},
  year = {2019},
}
~~~

Source: [0142-nushell-nushell.md](markdown-export/0142-nushell-nushell.md#L69) | Repository: nushell/nushell | Repository URL: https://github.com/nushell/nushell | Markdown source: README.md | SHA: 923397a266a8a516f28923456172769cf58bfc66 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~rust
$nu.config-path
~~~

Source: [0143-SortableJS-Sortable.md](markdown-export/0143-SortableJS-Sortable.md#L397) | Repository: SortableJS/Sortable | Repository URL: https://github.com/SortableJS/Sortable | Markdown source: README.md | SHA: 9feb83e3844f8095d10bd6e8a5477c087d5e44cf | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~css
.my-handle {
	cursor: move;
	cursor: -webkit-grabbing;
}
~~~

Source: [0143-SortableJS-Sortable.md](markdown-export/0143-SortableJS-Sortable.md#L437) | Repository: SortableJS/Sortable | Repository URL: https://github.com/SortableJS/Sortable | Markdown source: README.md | SHA: 9feb83e3844f8095d10bd6e8a5477c087d5e44cf | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~css
.ghost {
  opacity: 0.4;
}
~~~

Source: [0143-SortableJS-Sortable.md](markdown-export/0143-SortableJS-Sortable.md#L458) | Repository: SortableJS/Sortable | Repository URL: https://github.com/SortableJS/Sortable | Markdown source: README.md | SHA: 9feb83e3844f8095d10bd6e8a5477c087d5e44cf | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~css
.chosen {
  color: #fff;
  background-color: #c00;
}
~~~

Source: [0143-SortableJS-Sortable.md](markdown-export/0143-SortableJS-Sortable.md#L527) | Repository: SortableJS/Sortable | Repository URL: https://github.com/SortableJS/Sortable | Markdown source: README.md | SHA: 9feb83e3844f8095d10bd6e8a5477c087d5e44cf | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~css
ul:empty {
  padding-bottom: 20px;
}
~~~

Source: [0144-python-poetry-poetry.md](markdown-export/0144-python-poetry-poetry.md#L18) | Repository: python-poetry/poetry | Repository URL: https://github.com/python-poetry/poetry | Markdown source: README.md | SHA: d32cd09a04d9a31c8b2aa8ff732b8c8dc5b9141d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~toml
[tool.poetry]
name = "my-package"
version = "0.1.0"
description = "The description of the package"

license = "MIT"

authors = [
    "Sébastien Eustace <sebastien@eustace.io>"
]

repository = "https://github.com/python-poetry/poetry"
homepage = "https://python-poetry.org"

# README file(s) are used as the package description
readme = ["README.md", "LICENSE"]

# Keywords (translated to tags on the package index)
keywords = ["packaging", "poetry"]

[tool.poetry.dependencies]
# Compatible Python versions
python = ">=3.8"
# Standard dependency with semver constraints
aiohttp = "^3.8.1"
# Dependency with extras
requests = { version = "^2.28", extras = ["security"] }
# Version-specific dependencies with prereleases allowed
tomli = { version = "^2.0.1", python = "<3.11", allow-prereleases = true }
# Git dependencies
cleo = { git = "https://github.com/python-poetry/cleo.git", branch = "main" }
# Optional dependencies (installed by extras)
pendulum = { version = "^2.1.2", optional = true }

# Dependency groups are supported for organizing your dependencies
[tool.poetry.group.dev.dependencies]
pytest = "^7.1.2"
pytest-cov = "^3.0"

# ...and can be installed only when explicitly requested
[tool.poetry.group.docs]
optional = true
[tool.poetry.group.docs.dependencies]
Sphinx = "^5.1.1"

# Python-style entrypoints and scripts are easily expressed
[tool.poetry.scripts]
my-script = "my_package:main"
~~~

Source: [0154-labstack-echo.md](markdown-export/0154-labstack-echo.md#L74) | Repository: labstack/echo | Repository URL: https://github.com/labstack/echo | Markdown source: README.md | SHA: 351ba3c55e08a3f4e993b8e3af29f14d7f15079b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~go
package main

import (
  "github.com/labstack/echo/v4"
  "github.com/labstack/echo/v4/middleware"
  "net/http"
)

func main() {
  // Echo instance
  e := echo.New()

  // Middleware
  e.Use(middleware.Logger())
  e.Use(middleware.Recover())

  // Routes
  e.GET("/", hello)

  // Start server
  e.Logger.Fatal(e.Start(":1323"))
}

// Handler
func hello(c echo.Context) error {
  return c.String(http.StatusOK, "Hello, World!")
}
~~~

Source: [0163-zeromicro-go-zero.md](markdown-export/0163-zeromicro-go-zero.md#L142) | Repository: zeromicro/go-zero | Repository URL: https://github.com/zeromicro/go-zero | Markdown source: readme.md | SHA: 63800fc7794c170762a5c23556388ea237bc02c6 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~go
type (
  Request {
    Name string `path:"name,options=[you,me]"` // parameters are auto validated
  }

  Response {
    Message string `json:"message"`
  }
)

service greet-api {
  @handler GreetHandler
  get /greet/from/:name(Request) returns (Response)
}
~~~

Source: [0163-zeromicro-go-zero.md](markdown-export/0163-zeromicro-go-zero.md#L173) | Repository: zeromicro/go-zero | Repository URL: https://github.com/zeromicro/go-zero | Markdown source: readme.md | SHA: 63800fc7794c170762a5c23556388ea237bc02c6 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~Plain Text
├── greet
│   ├── etc
│   │   └── greet-api.yaml        // configuration file
│   ├── greet.go                  // main file
│   └── internal
│       ├── config
│       │   └── config.go         // configuration definition
│       ├── handler
│       │   ├── greethandler.go   // get/put/post/delete routes are defined here
│       │   └── routes.go         // routes list
│       ├── logic
│       │   └── greetlogic.go     // request logic can be written here
│       ├── svc
│       │   └── servicecontext.go // service context, mysql/redis can be passed in here
│       └── types
│           └── types.go          // request/response defined here
└── greet.api                     // api description file
~~~

Source: [0163-zeromicro-go-zero.md](markdown-export/0163-zeromicro-go-zero.md#L212) | Repository: zeromicro/go-zero | Repository URL: https://github.com/zeromicro/go-zero | Markdown source: readme.md | SHA: 63800fc7794c170762a5c23556388ea237bc02c6 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~http
HTTP/1.1 200 OK
Date: Sun, 30 Aug 2020 15:32:35 GMT
Content-Length: 0
~~~

Source: [0164-fzaninotto-Faker.md](markdown-export/0164-fzaninotto-Faker.md#L62) | Repository: fzaninotto/Faker | Repository URL: https://github.com/fzaninotto/Faker | Markdown source: readme.md | SHA: 32c194bed1f41146b7350692d76713e468577224 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~php
<?php
# When installed via composer
require_once 'vendor/autoload.php';
~~~

Source: [0164-fzaninotto-Faker.md](markdown-export/0164-fzaninotto-Faker.md#L69) | Repository: fzaninotto/Faker | Repository URL: https://github.com/fzaninotto/Faker | Markdown source: readme.md | SHA: 32c194bed1f41146b7350692d76713e468577224 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~php
<?php
# Load Fakers own autoloader
require_once '/path/to/Faker/src/autoload.php';
~~~

Source: [0164-fzaninotto-Faker.md](markdown-export/0164-fzaninotto-Faker.md#L80) | Repository: fzaninotto/Faker | Repository URL: https://github.com/fzaninotto/Faker | Markdown source: readme.md | SHA: 32c194bed1f41146b7350692d76713e468577224 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~php
<?php
// use the factory to create a Faker\Generator instance
$faker = Faker\Factory::create();

// generate data by accessing properties
echo $faker->name;
  // 'Lucy Cechtelar';
echo $faker->address;
  // "426 Jordy Lodge
  // Cartwrightshire, SC 88120-6700"
echo $faker->text;
  // Dolores sit sint laboriosam dolorem culpa et autem. Beatae nam sunt fugit
  // et sit et mollitia sed.
  // Fuga deserunt tempora facere magni omnis. Omnis quia temporibus laudantium
  // sit minima sint.
~~~

Source: [0164-fzaninotto-Faker.md](markdown-export/0164-fzaninotto-Faker.md#L100) | Repository: fzaninotto/Faker | Repository URL: https://github.com/fzaninotto/Faker | Markdown source: readme.md | SHA: 32c194bed1f41146b7350692d76713e468577224 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~php
<?php
for ($i = 0; $i < 10; $i++) {
  echo $faker->name, "\n";
}
  // Adaline Reichel
  // Dr. Santa Prosacco DVM
  // Noemy Vandervort V
  // Lexi O'Conner
  // Gracie Weber
  // Roscoe Johns
  // Emmett Lebsack
  // Keegan Thiel
  // Wellington Koelpin II
  // Ms. Karley Kiehn V
~~~

Source: [0164-fzaninotto-Faker.md](markdown-export/0164-fzaninotto-Faker.md#L337) | Repository: fzaninotto/Faker | Repository URL: https://github.com/fzaninotto/Faker | Markdown source: readme.md | SHA: 32c194bed1f41146b7350692d76713e468577224 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~php
// unique() forces providers to return unique values
$values = array();
for ($i = 0; $i < 10; $i++) {
  // get a random digit, but always a new one, to avoid duplicates
  $values []= $faker->unique()->randomDigit;
}
print_r($values); // [4, 1, 8, 5, 0, 2, 6, 9, 7, 3]

// providers with a limited range will throw an exception when no new unique value can be generated
$values = array();
try {
  for ($i = 0; $i < 10; $i++) {
    $values []= $faker->unique()->randomDigitNotNull;
  }
} catch (\OverflowException $e) {
  echo "There are only 9 unique digits not null, Faker can't generate 10 of them!";
}

// you can reset the unique modifier for all providers by passing true as first argument
$faker->unique($reset = true)->randomDigitNotNull; // will not throw OverflowException since unique() was reset
// tip: unique() keeps one array of values per provider

// optional() sometimes bypasses the provider to return a default value instead (which defaults to NULL)
$values = array();
for ($i = 0; $i < 10; $i++) {
  // get a random digit, but also null sometimes
  $values []= $faker->optional()->randomDigit;
}
print_r($values); // [1, 4, null, 9, 5, null, null, 4, 6, null]

// optional() accepts a weight argument to specify the probability of receiving the default value.
// 0 will always return the default value; 1 will always return the provider. Default weight is 0.5 (50% chance).
$faker->optional($weight = 0.1)->randomDigit; // 90% chance of NULL
$faker->optional($weight = 0.9)->randomDigit; // 10% chance of NULL

// optional() accepts a default argument to specify the default value to return.
// Defaults to NULL.
$faker->optional($weight = 0.5, $default = false)->randomDigit; // 50% chance of FALSE
$faker->optional($weight = 0.9, $default = 'abc')->word; // 10% chance of 'abc'

// valid() only accepts valid values according to the passed validator functions
$values = array();
$evenValidator = function($digit) {
	return $digit % 2 === 0;
};
for ($i = 0; $i < 10; $i++) {
	$values []= $faker->valid($evenValidator)->randomDigit;
}
print_r($values); // [0, 4, 8, 4, 2, 6, 0, 8, 8, 6]

// just like unique(), valid() throws an overflow exception when it can't generate a valid value
$values = array();
try {
  $faker->valid($evenValidator)->randomElement([1, 3, 5, 7, 9]);
} catch (\OverflowException $e) {
  echo "Can't pick an even number in that set!";
}
~~~

Source: [0164-fzaninotto-Faker.md](markdown-export/0164-fzaninotto-Faker.md#L399) | Repository: fzaninotto/Faker | Repository URL: https://github.com/fzaninotto/Faker | Markdown source: readme.md | SHA: 32c194bed1f41146b7350692d76713e468577224 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~php
$faker->optional()->passthrough(mt_rand(5, 15));
~~~

Source: [0164-fzaninotto-Faker.md](markdown-export/0164-fzaninotto-Faker.md#L407) | Repository: fzaninotto/Faker | Repository URL: https://github.com/fzaninotto/Faker | Markdown source: readme.md | SHA: 32c194bed1f41146b7350692d76713e468577224 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~php
<?php
$faker = Faker\Factory::create('fr_FR'); // create a French faker
for ($i = 0; $i < 10; $i++) {
  echo $faker->name, "\n";
}
  // Luce du Coulon
  // Auguste Dupont
  // Roger Le Voisin
  // Alexandre Lacroix
  // Jacques Humbert-Roy
  // Thérèse Guillet-Andre
  // Gilles Gros-Bodin
  // Amélie Pires
  // Marcel Laporte
  // Geneviève Marchal
~~~

Source: [0164-fzaninotto-Faker.md](markdown-export/0164-fzaninotto-Faker.md#L438) | Repository: fzaninotto/Faker | Repository URL: https://github.com/fzaninotto/Faker | Markdown source: readme.md | SHA: 32c194bed1f41146b7350692d76713e468577224 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~php
<?php
$generator = \Faker\Factory::create();
$populator = new \Faker\ORM\Propel\Populator($generator);
$populator->addEntity('Author', 5);
$populator->addEntity('Book', 10);
$insertedPKs = $populator->execute();
~~~

Source: [0164-fzaninotto-Faker.md](markdown-export/0164-fzaninotto-Faker.md#L632) | Repository: fzaninotto/Faker | Repository URL: https://github.com/fzaninotto/Faker | Markdown source: readme.md | SHA: 32c194bed1f41146b7350692d76713e468577224 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~xml
<?xml version="1.0" encoding="UTF-8"?>
<contacts>
  <contact firstName="Ona" lastName="Bednar" email="schamberger.frank@wuckert.com">
    <phone number="1-265-479-1196x714"/>
    <address>
      <street>182 Harrison Cove</street>
      <city>North Lloyd</city>
      <postcode>45577</postcode>
      <state>Alabama</state>
    </address>
    <company name="Veum, Funk and Shanahan" catchPhrase="Function-based stable solution">
      <offer>orchestrate compelling web-readiness</offer>
    </company>
    <details>
<![CDATA[
Alias accusantium voluptatum autem nobis cumque neque modi. Voluptatem error molestiae consequatur alias.
Illum commodi molestiae aut repellat id. Et sit consequuntur aut et ullam asperiores. Cupiditate culpa voluptatem et mollitia dolor. Nisi praesentium qui ut.
]]>
    </details>
  </contact>
  <contact firstName="Aurelie" lastName="Paucek" email="alfonzo55@durgan.com">
    <phone number="863.712.1363x9425"/>
    <address>
      <street>90111 Hegmann Inlet</street>
      <city>South Geovanymouth</city>
      <postcode>69961-9311</postcode>
      <state>Colorado</state>
    </address>
    <company name="Krajcik-Grimes" catchPhrase="Switchable cohesive instructionset">
    </company>
  </contact>
  <contact firstName="Clifton" lastName="Kshlerin" email="kianna.wiegand@framiwyman.info">
    <phone number="692-194-4746"/>
    <address>
      <street>9791 Nona Corner</street>
      <city>Harberhaven</city>
      <postcode>74062-8191</postcode>
      <state>RhodeIsland</state>
    </address>
    <company name="Rosenbaum-Aufderhar" catchPhrase="Realigned asynchronous encryption">
    </company>
  </contact>
  <contact firstName="Alexandre" lastName="Orn" email="thelma37@erdmancorwin.biz">
    <phone number="189.655.8677x027"/>
    <address>
      <street>11161 Schultz Via</street>
      <city>Feilstad</city>
      <postcode>98019</postcode>
      <state>NewJersey</state>
    </address>
    <company name="O'Hara-Prosacco" catchPhrase="Re-engineered solution-oriented algorithm">
      <director name="Dr. Berenice Auer V" />
    </company>
    <details>
<![CDATA[
Ut itaque et quaerat doloremque eum praesentium. Rerum in saepe dolorem. Explicabo qui consequuntur commodi minima rem.
Harum temporibus rerum dolores. Non molestiae id dolorem placeat.
Aut asperiores nihil eius repellendus. Vero nihil corporis voluptatem explicabo commodi. Occaecati omnis blanditiis beatae quod aspernatur eos.
]]>
    </details>
  </contact>
  <contact firstName="Katelynn" lastName="Kohler" email="reinger.trudie@stiedemannjakubowski.com">
    <phone number="(665)713-1657"/>
    <address>
      <street>6106 Nader Village Suite 753</street>
      <city>McLaughlinstad</city>
      <postcode>43189-8621</postcode>
      <state>Missouri</state>
    </address>
    <company name="Herman-Tremblay" catchPhrase="Object-based explicit service-desk">
      <offer>expedite viral synergies</offer>
      <director name="Arden Deckow" />
    </company>
  </contact>
  <contact firstName="Blanca" lastName="Stark" email="tad27@feest.net">
    <phone number="168.719.4692x87177"/>
    <address>
      <street>7546 Kuvalis Plaza</street>
      <city>South Wilfrid</city>
      <postcode>77069</postcode>
      <state>Georgia</state>
    </address>
    <company name="Upton, Braun and Rowe" catchPhrase="Visionary leadingedge pricingstructure">
    </company>
  </contact>
  <contact firstName="Rene" lastName="Spencer" email="anibal28@armstrong.info">
    <phone number="715.222.0095x175"/>
    <birth date="2008-08-07" place="Zulaufborough"/>
    <address>
      <street>478 Daisha Landing Apt. 510</street>
      <city>West Lizethhaven</city>
      <postcode>30566-5362</postcode>
      <state>WestVirginia</state>
    </address>
    <company name="Wiza Inc" catchPhrase="Persevering reciprocal approach">
      <offer>orchestrate dynamic networks</offer>
      <director name="Erwin Nienow" />
    </company>
    <details>
<![CDATA[
Dolorem consequatur voluptates unde optio unde. Accusantium dolorem est est architecto impedit. Corrupti et provident quo.
Reprehenderit dolores aut quidem suscipit repudiandae corporis error. Molestiae enim aperiam illo.
Et similique qui non expedita quia dolorum. Ex rem incidunt ea accusantium temporibus minus non.
]]>
    </details>
  </contact>
  <contact firstName="Alessandro" lastName="Hagenes" email="tbreitenberg@oharagorczany.com">
    <phone number="1-284-958-6768"/>
    <address>
      <street>1251 Koelpin Mission</street>
      <city>North Revastad</city>
      <postcode>81620</postcode>
      <state>Maryland</state>
    </address>
    <company name="Stiedemann-Bruen" catchPhrase="Re-engineered 24/7 success">
    </company>
  </contact>
  <contact firstName="Novella" lastName="Rutherford" email="claud65@bogisich.biz">
    <phone number="(091)825-7971"/>
    <address>
      <street>6396 Langworth Hills Apt. 446</street>
      <city>New Carlos</city>
      <postcode>89399-0268</postcode>
      <state>Wyoming</state>
    </address>
    <company name="Stroman-Legros" catchPhrase="Expanded 4thgeneration moratorium">
      <director name="Earlene Bayer" />
    </company>
  </contact>
  <contact firstName="Andreane" lastName="Mann" email="meggie17@ornbaumbach.com">
    <phone number="941-659-9982x5689"/>
    <birth date="1934-02-21" place="Stantonborough"/>
    <address>
      <street>2246 Kreiger Station Apt. 291</street>
      <city>Kaydenmouth</city>
      <postcode>11397-1072</postcode>
      <state>Wyoming</state>
    </address>
    <company name="Lebsack, Bernhard and Kiehn" catchPhrase="Persevering actuating framework">
      <offer>grow sticky portals</offer>
    </company>
    <details>
<![CDATA[
Quia dolor ut quia error libero. Enim facilis iusto earum et minus rerum assumenda. Quia doloribus et reprehenderit ut. Occaecati voluptatum dolor voluptatem vitae qui velit quia.
Fugiat non in itaque sunt nobis totam. Sed nesciunt est deleniti cumque alias. Repudiandae quo aut numquam modi dicta libero.
]]>
    </details>
  </contact>
</contacts>
~~~

Source: [0168-expo-expo.md](markdown-export/0168-expo-expo.md#L103) | Repository: expo/expo | Repository URL: https://github.com/expo/expo | Markdown source: README.md | SHA: f37becc8dd6721bd09f3ef17e78a46152946ba58 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~md
[![runs with Expo Go](https://img.shields.io/badge/Runs%20with%20Expo%20Go-000.svg?style=flat-square&logo=EXPO&labelColor=f3f3f3&logoColor=000)](https://expo.dev/client)

[![runs with Expo Go](https://img.shields.io/badge/Runs%20with%20Expo%20Go-4630EB.svg?style=flat-square&logo=EXPO&labelColor=f3f3f3&logoColor=000)](https://expo.dev/client)
~~~

Source: [0172-Automattic-mongoose.md](markdown-export/0172-Automattic-mongoose.md#L224) | Repository: Automattic/mongoose | Repository URL: https://github.com/Automattic/mongoose | Markdown source: README.md | SHA: b8f0836bc48e96590d60c7bd7d17a2c33cfa7275 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~txt
comments: [Comment]
~~~

Source: [0179-tj-commander.js.md](markdown-export/0179-tj-commander.js.md#L91) | Repository: tj/commander.js | Repository URL: https://github.com/tj/commander.js | Markdown source: Readme.md | SHA: cdd43ed58429a1dbdc44dd04e23c31d23cc70b53 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~console
$ node split.js -s / --fits a/b/c
error: unknown option '--fits'
(Did you mean --first?)
$ node split.js -s / --first a/b/c
[ 'a' ]
~~~

Source: [0179-tj-commander.js.md](markdown-export/0179-tj-commander.js.md#L125) | Repository: tj/commander.js | Repository URL: https://github.com/tj/commander.js | Markdown source: Readme.md | SHA: cdd43ed58429a1dbdc44dd04e23c31d23cc70b53 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~console
$ node string-util.js help split
Usage: string-util split [options] <string>

Split a string into substrings and display as an array.

Arguments:
  string                  string to split

Options:
  --first                 display just the first substring
  -s, --separator <char>  separator character (default: ",")
  -h, --help              display help for command

$ node string-util.js split --separator=/ a/b/c
[ 'a', 'b', 'c' ]
~~~

Source: [0179-tj-commander.js.md](markdown-export/0179-tj-commander.js.md#L789) | Repository: tj/commander.js | Repository URL: https://github.com/tj/commander.js | Markdown source: Readme.md | SHA: cdd43ed58429a1dbdc44dd04e23c31d23cc70b53 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~Text
Usage: custom-help [options]

Options:
  -f, --foo   enable some foo
  -h, --help  display help for command

Example call:
  $ custom-help --help
~~~

Source: [0179-tj-commander.js.md](markdown-export/0179-tj-commander.js.md#L880) | Repository: tj/commander.js | Repository URL: https://github.com/tj/commander.js | Markdown source: Readme.md | SHA: cdd43ed58429a1dbdc44dd04e23c31d23cc70b53 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~Text
Usage: my-command [global options] command
~~~

Source: [0188-sampotts-plyr.md](markdown-export/0188-sampotts-plyr.md#L263) | Repository: sampotts/plyr | Repository URL: https://github.com/sampotts/plyr | Markdown source: README.md | SHA: bd95976f440ee6f424b3b7a2219232175c6d01e8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~css
:root {
  --plyr-color-main: #1ac266;
}
~~~

Source: [0188-sampotts-plyr.md](markdown-export/0188-sampotts-plyr.md#L271) | Repository: sampotts/plyr | Repository URL: https://github.com/sampotts/plyr | Markdown source: README.md | SHA: bd95976f440ee6f424b3b7a2219232175c6d01e8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~css
.player {
  --plyr-color-main: #1ac266;
}
~~~

Source: [0193-SDWebImage-SDWebImage.md](markdown-export/0193-SDWebImage-SDWebImage.md#L166) | Repository: SDWebImage/SDWebImage | Repository URL: https://github.com/SDWebImage/SDWebImage | Markdown source: README.md | SHA: cb6c3a4867f788575b63028ebe12ffaa0e27334d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~swift
import SDWebImage

imageView.sd_setImage(with: URL(string: "http://www.domain.com/path/to/image.jpg"), placeholderImage: UIImage(named: "placeholder.png"))
~~~

Source: [0193-SDWebImage-SDWebImage.md](markdown-export/0193-SDWebImage-SDWebImage.md#L196) | Repository: SDWebImage/SDWebImage | Repository URL: https://github.com/SDWebImage/SDWebImage | Markdown source: README.md | SHA: cb6c3a4867f788575b63028ebe12ffaa0e27334d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~swift
let imageView = SDAnimatedImageView()
let animatedImage = SDAnimatedImage(named: "image.gif")
imageView.image = animatedImage
~~~

Source: [0193-SDWebImage-SDWebImage.md](markdown-export/0193-SDWebImage-SDWebImage.md#L280) | Repository: SDWebImage/SDWebImage | Repository URL: https://github.com/SDWebImage/SDWebImage | Markdown source: README.md | SHA: cb6c3a4867f788575b63028ebe12ffaa0e27334d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~swift
let package = Package(
    // 5.1.0 ..< 6.0.0
    dependencies: [
        .package(url: "https://github.com/SDWebImage/SDWebImage.git", from: "5.1.0")
    ],
    // ...
)
~~~

Source: [0193-SDWebImage-SDWebImage.md](markdown-export/0193-SDWebImage-SDWebImage.md#L335) | Repository: SDWebImage/SDWebImage | Repository URL: https://github.com/SDWebImage/SDWebImage | Markdown source: README.md | SHA: cb6c3a4867f788575b63028ebe12ffaa0e27334d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objecitivec
@import SDWebImage;
~~~

Source: [0195-deezer-spleeter.md](markdown-export/0195-deezer-spleeter.md#L96) | Repository: deezer/spleeter | Repository URL: https://github.com/deezer/spleeter | Markdown source: README.md | SHA: 58be62053ba626c69e4c02d1a0860d6db9f3adb6 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~BibTeX
@article{spleeter2020,
  doi = {10.21105/joss.02154},
  url = {https://doi.org/10.21105/joss.02154},
  year = {2020},
  publisher = {The Open Journal},
  volume = {5},
  number = {50},
  pages = {2154},
  author = {Romain Hennequin and Anis Khlif and Felix Voituret and Manuel Moussallam},
  title = {Spleeter: a fast and efficient music source separation tool with pre-trained models},
  journal = {Journal of Open Source Software},
  note = {Deezer Research}
}
~~~

Source: [0199-feathericons-feather.md](markdown-export/0199-feathericons-feather.md#L205) | Repository: feathericons/feather | Repository URL: https://github.com/feathericons/feather | Markdown source: README.md | SHA: ac5316036fd28356c3356eec82defd39f2a46adc | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~css
.feather {
  width: 24px;
  height: 24px;
  stroke: currentColor;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
  fill: none;
}
~~~

Source: [0205-valyala-fasthttp.md](markdown-export/0205-valyala-fasthttp.md#L187) | Repository: valyala/fasthttp | Repository URL: https://github.com/valyala/fasthttp | Markdown source: README.md | SHA: cbdb9de23062b1a652e7f4f68a1d2e4e9301dc9f | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~go
type MyHandler struct {
	foobar string
}

// request handler in net/http style, i.e. method bound to MyHandler struct.
func (h *MyHandler) HandleFastHTTP(ctx *fasthttp.RequestCtx) {
	// notice that we may access MyHandler properties here - see h.foobar.
	fmt.Fprintf(ctx, "Hello, world! Requested path is %q. Foobar is %q",
		ctx.Path(), h.foobar)
}

// request handler in fasthttp style, i.e. just plain function.
func fastHTTPHandler(ctx *fasthttp.RequestCtx) {
	fmt.Fprintf(ctx, "Hi there! RequestURI is %q", ctx.RequestURI())
}

// pass bound struct method to fasthttp
myHandler := &MyHandler{
	foobar: "foobar",
}
fasthttp.ListenAndServe(":8080", myHandler.HandleFastHTTP)

// pass plain function to fasthttp
fasthttp.ListenAndServe(":8081", fastHTTPHandler)
~~~

Source: [0205-valyala-fasthttp.md](markdown-export/0205-valyala-fasthttp.md#L220) | Repository: valyala/fasthttp | Repository URL: https://github.com/valyala/fasthttp | Markdown source: README.md | SHA: cbdb9de23062b1a652e7f4f68a1d2e4e9301dc9f | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~go
// net/http request handler
requestHandler := func(w http.ResponseWriter, r *http.Request) {
	switch r.URL.Path {
	case "/foo":
		fooHandler(w, r)
	case "/bar":
		barHandler(w, r)
	default:
		http.Error(w, "Unsupported path", http.StatusNotFound)
	}
}
~~~

Source: [0205-valyala-fasthttp.md](markdown-export/0205-valyala-fasthttp.md#L234) | Repository: valyala/fasthttp | Repository URL: https://github.com/valyala/fasthttp | Markdown source: README.md | SHA: cbdb9de23062b1a652e7f4f68a1d2e4e9301dc9f | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~go
// the corresponding fasthttp request handler
requestHandler := func(ctx *fasthttp.RequestCtx) {
	switch string(ctx.Path()) {
	case "/foo":
		fooHandler(ctx)
	case "/bar":
		barHandler(ctx)
	default:
		ctx.Error("Unsupported path", fasthttp.StatusNotFound)
	}
}
~~~

Source: [0205-valyala-fasthttp.md](markdown-export/0205-valyala-fasthttp.md#L252) | Repository: valyala/fasthttp | Repository URL: https://github.com/valyala/fasthttp | Markdown source: README.md | SHA: cbdb9de23062b1a652e7f4f68a1d2e4e9301dc9f | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~go
requestHandler := func(ctx *fasthttp.RequestCtx) {
	// set some headers and status code first
	ctx.SetContentType("foo/bar")
	ctx.SetStatusCode(fasthttp.StatusOK)

	// then write the first part of body
	fmt.Fprintf(ctx, "this is the first part of body\n")

	// then set more headers
	ctx.Response.Header.Set("Foo-Bar", "baz")

	// then write more body
	fmt.Fprintf(ctx, "this is the second part of body\n")

	// then override already written body
	ctx.SetBody([]byte("this is completely new body contents"))

	// then update status code
	ctx.SetStatusCode(fasthttp.StatusNotFound)

	// basically, anything may be updated many times before
	// returning from RequestHandler.
	//
	// Unlike net/http fasthttp doesn't put response to the wire until
	// returning from RequestHandler.
}
~~~

Source: [0205-valyala-fasthttp.md](markdown-export/0205-valyala-fasthttp.md#L294) | Repository: valyala/fasthttp | Repository URL: https://github.com/valyala/fasthttp | Markdown source: README.md | SHA: cbdb9de23062b1a652e7f4f68a1d2e4e9301dc9f | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~go
// net/http code

m := &http.ServeMux{}
m.HandleFunc("/foo", fooHandlerFunc)
m.HandleFunc("/bar", barHandlerFunc)
m.Handle("/baz", bazHandler)

http.ListenAndServe(":80", m)
~~~

Source: [0205-valyala-fasthttp.md](markdown-export/0205-valyala-fasthttp.md#L305) | Repository: valyala/fasthttp | Repository URL: https://github.com/valyala/fasthttp | Markdown source: README.md | SHA: cbdb9de23062b1a652e7f4f68a1d2e4e9301dc9f | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~go
// the corresponding fasthttp code
m := func(ctx *fasthttp.RequestCtx) {
	switch string(ctx.Path()) {
	case "/foo":
		fooHandlerFunc(ctx)
	case "/bar":
		barHandlerFunc(ctx)
	case "/baz":
		bazHandler.HandlerFunc(ctx)
	default:
		ctx.Error("not found", fasthttp.StatusNotFound)
	}
}

fasthttp.ListenAndServe(":80", m)
~~~

Source: [0222-dandavison-delta.md](markdown-export/0222-dandavison-delta.md#L20) | Repository: dandavison/delta | Repository URL: https://github.com/dandavison/delta | Markdown source: README.md | SHA: 06035437a9467d497e1740f0b3963a2f54ba96f0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~gitconfig
[core]
    pager = delta

[interactive]
    diffFilter = delta --color-only

[delta]
    navigate = true    # use n and N to move between diff sections
    light = false      # set to true if you're in a terminal w/ a light background color (e.g. the default macOS terminal)

[merge]
    conflictstyle = diff3

[diff]
    colorMoved = default
~~~

Source: [0222-dandavison-delta.md](markdown-export/0222-dandavison-delta.md#L147) | Repository: dandavison/delta | Repository URL: https://github.com/dandavison/delta | Markdown source: README.md | SHA: 06035437a9467d497e1740f0b3963a2f54ba96f0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~gitconfig
[delta]
    side-by-side = true
~~~

Source: [0222-dandavison-delta.md](markdown-export/0222-dandavison-delta.md#L164) | Repository: dandavison/delta | Repository URL: https://github.com/dandavison/delta | Markdown source: README.md | SHA: 06035437a9467d497e1740f0b3963a2f54ba96f0 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~gitconfig
[delta]
    line-numbers = true
~~~

Source: [0224-SnapKit-SnapKit.md](markdown-export/0224-SnapKit-SnapKit.md#L56) | Repository: SnapKit/SnapKit | Repository URL: https://github.com/SnapKit/SnapKit | Markdown source: README.md | SHA: e1be307f246cf994dde29f21f243fb3588774cc1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ruby
source 'https://github.com/CocoaPods/Specs.git'
platform :ios, '10.0'
use_frameworks!

target '<Your Target Name>' do
    pod 'SnapKit', '~> 5.7.0'
end
~~~

Source: [0224-SnapKit-SnapKit.md](markdown-export/0224-SnapKit-SnapKit.md#L85) | Repository: SnapKit/SnapKit | Repository URL: https://github.com/SnapKit/SnapKit | Markdown source: README.md | SHA: e1be307f246cf994dde29f21f243fb3588774cc1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ogdl
github "SnapKit/SnapKit" ~> 5.0.0
~~~

Source: [0224-SnapKit-SnapKit.md](markdown-export/0224-SnapKit-SnapKit.md#L99) | Repository: SnapKit/SnapKit | Repository URL: https://github.com/SnapKit/SnapKit | Markdown source: README.md | SHA: e1be307f246cf994dde29f21f243fb3588774cc1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~swift
dependencies: [
    .package(url: "https://github.com/SnapKit/SnapKit.git", .upToNextMajor(from: "5.0.1"))
]
~~~

Source: [0224-SnapKit-SnapKit.md](markdown-export/0224-SnapKit-SnapKit.md#L115) | Repository: SnapKit/SnapKit | Repository URL: https://github.com/SnapKit/SnapKit | Markdown source: README.md | SHA: e1be307f246cf994dde29f21f243fb3588774cc1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~swift
import SnapKit

class MyViewController: UIViewController {

    lazy var box = UIView()

    override func viewDidLoad() {
        super.viewDidLoad()

        self.view.addSubview(box)
        box.backgroundColor = .green
        box.snp.makeConstraints { (make) -> Void in
           make.width.height.equalTo(50)
           make.center.equalTo(self.view)
        }
    }

}
~~~

Source: [0251-vueuse-vueuse.md](markdown-export/0251-vueuse-vueuse.md#L89) | Repository: vueuse/vueuse | Repository URL: https://github.com/vueuse/vueuse | Markdown source: README.md | SHA: 342e2e26e37d8c2c57fa39400869ec699b5bed56 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vue
<script src="https://unpkg.com/@vueuse/shared"></script>

<script src="https://unpkg.com/@vueuse/core"></script>
~~~

Source: [0253-NginxProxyManager-nginx-proxy-manager.md](markdown-export/0253-NginxProxyManager-nginx-proxy-manager.md#L58) | Repository: NginxProxyManager/nginx-proxy-manager | Repository URL: https://github.com/NginxProxyManager/nginx-proxy-manager | Markdown source: README.md | SHA: e6880c5f0f65e6b7f23d0875ef5977de27bf5823 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yml
version: '3.8'
services:
  app:
    image: 'jc21/nginx-proxy-manager:latest'
    restart: unless-stopped
    ports:
      - '80:80'
      - '81:81'
      - '443:443'
    volumes:
      - ./data:/data
      - ./letsencrypt:/etc/letsencrypt
~~~

Source: [0255-SnapKit-Masonry.md](markdown-export/0255-SnapKit-Masonry.md#L14) | Repository: SnapKit/Masonry | Repository URL: https://github.com/SnapKit/Masonry | Markdown source: README.md | SHA: d4286576e7e7a1133cb4cd6b0af19d9fc79c861e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~obj-c
UIView *superview = self.view;

UIView *view1 = [[UIView alloc] init];
view1.translatesAutoresizingMaskIntoConstraints = NO;
view1.backgroundColor = [UIColor greenColor];
[superview addSubview:view1];

UIEdgeInsets padding = UIEdgeInsetsMake(10, 10, 10, 10);

[superview addConstraints:@[

    //view1 constraints
    [NSLayoutConstraint constraintWithItem:view1
                                 attribute:NSLayoutAttributeTop
                                 relatedBy:NSLayoutRelationEqual
                                    toItem:superview
                                 attribute:NSLayoutAttributeTop
                                multiplier:1.0
                                  constant:padding.top],

    [NSLayoutConstraint constraintWithItem:view1
                                 attribute:NSLayoutAttributeLeft
                                 relatedBy:NSLayoutRelationEqual
                                    toItem:superview
                                 attribute:NSLayoutAttributeLeft
                                multiplier:1.0
                                  constant:padding.left],

    [NSLayoutConstraint constraintWithItem:view1
                                 attribute:NSLayoutAttributeBottom
                                 relatedBy:NSLayoutRelationEqual
                                    toItem:superview
                                 attribute:NSLayoutAttributeBottom
                                multiplier:1.0
                                  constant:-padding.bottom],

    [NSLayoutConstraint constraintWithItem:view1
                                 attribute:NSLayoutAttributeRight
                                 relatedBy:NSLayoutRelationEqual
                                    toItem:superview
                                 attribute:NSLayoutAttributeRight
                                multiplier:1
                                  constant:-padding.right],

 ]];
~~~

Source: [0255-SnapKit-Masonry.md](markdown-export/0255-SnapKit-Masonry.md#L69) | Repository: SnapKit/Masonry | Repository URL: https://github.com/SnapKit/Masonry | Markdown source: README.md | SHA: d4286576e7e7a1133cb4cd6b0af19d9fc79c861e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~obj-c
UIEdgeInsets padding = UIEdgeInsetsMake(10, 10, 10, 10);

[view1 mas_makeConstraints:^(MASConstraintMaker *make) {
    make.top.equalTo(superview.mas_top).with.offset(padding.top); //with is an optional semantic filler
    make.left.equalTo(superview.mas_left).with.offset(padding.left);
    make.bottom.equalTo(superview.mas_bottom).with.offset(-padding.bottom);
    make.right.equalTo(superview.mas_right).with.offset(-padding.right);
}];
~~~

Source: [0255-SnapKit-Masonry.md](markdown-export/0255-SnapKit-Masonry.md#L81) | Repository: SnapKit/Masonry | Repository URL: https://github.com/SnapKit/Masonry | Markdown source: README.md | SHA: d4286576e7e7a1133cb4cd6b0af19d9fc79c861e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~obj-c
[view1 mas_makeConstraints:^(MASConstraintMaker *make) {
    make.edges.equalTo(superview).with.insets(padding);
}];
~~~

Source: [0255-SnapKit-Masonry.md](markdown-export/0255-SnapKit-Masonry.md#L104) | Repository: SnapKit/Masonry | Repository URL: https://github.com/SnapKit/Masonry | Markdown source: README.md | SHA: d4286576e7e7a1133cb4cd6b0af19d9fc79c861e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~obj-c
make.centerX.lessThanOrEqualTo(view2.mas_left);
~~~

Source: [0255-SnapKit-Masonry.md](markdown-export/0255-SnapKit-Masonry.md#L125) | Repository: SnapKit/Masonry | Repository URL: https://github.com/SnapKit/Masonry | Markdown source: README.md | SHA: d4286576e7e7a1133cb4cd6b0af19d9fc79c861e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~obj-c
//these two constraints are exactly the same
make.left.greaterThanOrEqualTo(label);
make.left.greaterThanOrEqualTo(label.mas_left);
~~~

Source: [0255-SnapKit-Masonry.md](markdown-export/0255-SnapKit-Masonry.md#L135) | Repository: SnapKit/Masonry | Repository URL: https://github.com/SnapKit/Masonry | Markdown source: README.md | SHA: d4286576e7e7a1133cb4cd6b0af19d9fc79c861e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~obj-c
//width >= 200 && width <= 400
make.width.greaterThanOrEqualTo(@200);
make.width.lessThanOrEqualTo(@400)
~~~

Source: [0255-SnapKit-Masonry.md](markdown-export/0255-SnapKit-Masonry.md#L143) | Repository: SnapKit/Masonry | Repository URL: https://github.com/SnapKit/Masonry | Markdown source: README.md | SHA: d4286576e7e7a1133cb4cd6b0af19d9fc79c861e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~obj-c
//creates view.left = view.superview.left + 10
make.left.lessThanOrEqualTo(@10)
~~~

Source: [0255-SnapKit-Masonry.md](markdown-export/0255-SnapKit-Masonry.md#L149) | Repository: SnapKit/Masonry | Repository URL: https://github.com/SnapKit/Masonry | Markdown source: README.md | SHA: d4286576e7e7a1133cb4cd6b0af19d9fc79c861e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~obj-c
make.top.mas_equalTo(42);
make.height.mas_equalTo(20);
make.size.mas_equalTo(CGSizeMake(50, 100));
make.edges.mas_equalTo(UIEdgeInsetsMake(10, 0, 10, 0));
make.left.mas_equalTo(view).mas_offset(UIEdgeInsetsMake(10, 0, 10, 0));
~~~

Source: [0255-SnapKit-Masonry.md](markdown-export/0255-SnapKit-Masonry.md#L162) | Repository: SnapKit/Masonry | Repository URL: https://github.com/SnapKit/Masonry | Markdown source: README.md | SHA: d4286576e7e7a1133cb4cd6b0af19d9fc79c861e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~obj-c
make.height.equalTo(@[view1.mas_height, view2.mas_height]);
make.height.equalTo(@[view1, view2]);
make.left.equalTo(@[view1, @100, view3.right]);
~~~

Source: [0255-SnapKit-Masonry.md](markdown-export/0255-SnapKit-Masonry.md#L179) | Repository: SnapKit/Masonry | Repository URL: https://github.com/SnapKit/Masonry | Markdown source: README.md | SHA: d4286576e7e7a1133cb4cd6b0af19d9fc79c861e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~obj-c
make.left.greaterThanOrEqualTo(label.mas_left).with.priorityLow();

make.top.equalTo(label.mas_top).with.priority(600);
~~~

Source: [0255-SnapKit-Masonry.md](markdown-export/0255-SnapKit-Masonry.md#L334) | Repository: SnapKit/Masonry | Repository URL: https://github.com/SnapKit/Masonry | Markdown source: README.md | SHA: d4286576e7e7a1133cb4cd6b0af19d9fc79c861e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objc
@implementation DIYCustomView

- (id)init {
    self = [super init];
    if (!self) return nil;

    // --- Create your views here ---
    self.button = [[UIButton alloc] init];

    return self;
}

// tell UIKit that you are using AutoLayout
+ (BOOL)requiresConstraintBasedLayout {
    return YES;
}

// this is Apple's recommended place for adding/updating constraints
- (void)updateConstraints {

    // --- remake/update constraints here
    [self.button remakeConstraints:^(MASConstraintMaker *make) {
        make.width.equalTo(@(self.buttonSize.width));
        make.height.equalTo(@(self.buttonSize.height));
    }];
    
    //according to apple super should be called at end of method
    [super updateConstraints];
}

- (void)didTapButton:(UIButton *)button {
    // --- Do your changes ie change variables that affect your layout etc ---
    self.buttonSize = CGSize(200, 200);

    // tell constraints they need updating
    [self setNeedsUpdateConstraints];
}

@end
~~~

Source: [0264-vim-airline-vim-airline.md](markdown-export/0264-vim-airline-vim-airline.md#L112) | Repository: vim-airline/vim-airline | Repository URL: https://github.com/vim-airline/vim-airline | Markdown source: README.md | SHA: bc82f9428b998f8ddb886231864fabd32f0fd0e3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vim
Plugin 'vim-airline/vim-airline'
Plugin 'vim-airline/vim-airline-themes'
~~~

Source: [0267-lobehub-lobe-chat.md](markdown-export/0267-lobehub-lobe-chat.md#L384) | Repository: lobehub/lobe-chat | Repository URL: https://github.com/lobehub/lobe-chat | Markdown source: README.md | SHA: beba6338ad8336fe7b4fe36ef57f4ebb1db23aae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~fish
$ docker run -d -p 3210:3210 \
  -e OPENAI_API_KEY=sk-xxxx \
  -e ACCESS_CODE=lobe66 \
  --name lobe-chat \
  lobehub/lobe-chat
~~~

Source: [0267-lobehub-lobe-chat.md](markdown-export/0267-lobehub-lobe-chat.md#L396) | Repository: lobehub/lobe-chat | Repository URL: https://github.com/lobehub/lobe-chat | Markdown source: README.md | SHA: beba6338ad8336fe7b4fe36ef57f4ebb1db23aae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~fish
$ docker run -d -p 3210:3210 \
  -e OPENAI_API_KEY=sk-xxxx \
  -e OPENAI_PROXY_URL=https://api-proxy.com/v1 \
  -e ACCESS_CODE=lobe66 \
  --name lobe-chat \
  lobehub/lobe-chat
~~~

Source: [0267-lobehub-lobe-chat.md](markdown-export/0267-lobehub-lobe-chat.md#L478) | Repository: lobehub/lobe-chat | Repository URL: https://github.com/lobehub/lobe-chat | Markdown source: README.md | SHA: beba6338ad8336fe7b4fe36ef57f4ebb1db23aae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~fish
$ git clone https://github.com/lobehub/lobe-chat.git
$ cd lobe-chat
$ pnpm install
$ pnpm dev
~~~

Source: [0271-ionic-team-ionicons.md](markdown-export/0271-ionic-team-ionicons.md#L75) | Repository: ionic-team/ionicons | Repository URL: https://github.com/ionic-team/ionicons | Markdown source: readme.md | SHA: abbf9b99fddf101820ca8e376ea09ecbba215291 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~css
ion-icon {
  font-size: 64px;
}
~~~

Source: [0271-ionic-team-ionicons.md](markdown-export/0271-ionic-team-ionicons.md#L85) | Repository: ionic-team/ionicons | Repository URL: https://github.com/ionic-team/ionicons | Markdown source: readme.md | SHA: abbf9b99fddf101820ca8e376ea09ecbba215291 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~css
ion-icon {
  color: blue;
}
~~~

Source: [0271-ionic-team-ionicons.md](markdown-export/0271-ionic-team-ionicons.md#L98) | Repository: ionic-team/ionicons | Repository URL: https://github.com/ionic-team/ionicons | Markdown source: readme.md | SHA: abbf9b99fddf101820ca8e376ea09ecbba215291 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~css
ion-icon {
  --ionicon-stroke-width: 16px;
}
~~~

Source: [0273-squidfunk-mkdocs-material.md](markdown-export/0273-squidfunk-mkdocs-material.md#L225) | Repository: squidfunk/mkdocs-material | Repository URL: https://github.com/squidfunk/mkdocs-material | Markdown source: README.md | SHA: 7ff65452e87fb960e2e18e3311c5b032ce611954 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yaml
theme:
  name: material
~~~

Source: [0278-tabler-tabler-icons.md](markdown-export/0278-tabler-tabler-icons.md#L123) | Repository: tabler/tabler-icons | Repository URL: https://github.com/tabler/tabler-icons | Markdown source: README.md | SHA: c92d011e22adaf4a63538982ec90743dbfc68a8c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vue
<template>
  <!-- basic usage -->
  <IconHome />

  <!-- set `stroke` color -->
  <IconHome color="red"/>
  <IconHome stroke="red"/>

  <!-- set custom `width` and `height` -->
  <IconHome size="36"/>

  <!-- set `stroke-width` -->
  <IconHome strokeWidth="2"/>
  <IconHome stroke-width="2"/>
</template>

<script>
// Returns Vue component
import { IconHome } from '@tabler/icons-vue';

export default {
  components: { IconHome }
};
</script>
~~~

Source: [0278-tabler-tabler-icons.md](markdown-export/0278-tabler-tabler-icons.md#L152) | Repository: tabler/tabler-icons | Repository URL: https://github.com/tabler/tabler-icons | Markdown source: README.md | SHA: c92d011e22adaf4a63538982ec90743dbfc68a8c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vue
<script setup>
// Import Vue component
import { IconHome } from '@tabler/icons-vue';
</script>

<template>
  <IconHome color="red" size="36" strokeWidth="2"/>
</template>
~~~

Source: [0286-redis-node-redis.md](markdown-export/0286-redis-node-redis.md#L64) | Repository: redis/node-redis | Repository URL: https://github.com/redis/node-redis | Markdown source: README.md | SHA: a590372b1b1175f8364f0a1667196fd05ec8ce64 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~typescript
import { createClient } from 'redis';

const client = await createClient()
  .on('error', err => console.log('Redis Client Error', err))
  .connect();

await client.set('key', 'value');
const value = await client.get('key');
await client.disconnect();
~~~

Source: [0286-redis-node-redis.md](markdown-export/0286-redis-node-redis.md#L78) | Repository: redis/node-redis | Repository URL: https://github.com/redis/node-redis | Markdown source: README.md | SHA: a590372b1b1175f8364f0a1667196fd05ec8ce64 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~typescript
createClient({
  url: 'redis://alice:foobared@awesome.redis.server:6380'
});
~~~

Source: [0286-redis-node-redis.md](markdown-export/0286-redis-node-redis.md#L92) | Repository: redis/node-redis | Repository URL: https://github.com/redis/node-redis | Markdown source: README.md | SHA: a590372b1b1175f8364f0a1667196fd05ec8ce64 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~typescript
// raw Redis commands
await client.HSET('key', 'field', 'value');
await client.HGETALL('key');

// friendly JavaScript commands
await client.hSet('key', 'field', 'value');
await client.hGetAll('key');
~~~

Source: [0286-redis-node-redis.md](markdown-export/0286-redis-node-redis.md#L104) | Repository: redis/node-redis | Repository URL: https://github.com/redis/node-redis | Markdown source: README.md | SHA: a590372b1b1175f8364f0a1667196fd05ec8ce64 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~typescript
await client.set('key', 'value', {
  EX: 10,
  NX: true
});
~~~

Source: [0286-redis-node-redis.md](markdown-export/0286-redis-node-redis.md#L113) | Repository: redis/node-redis | Repository URL: https://github.com/redis/node-redis | Markdown source: README.md | SHA: a590372b1b1175f8364f0a1667196fd05ec8ce64 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~typescript
await client.hGetAll('key'); // { field1: 'value1', field2: 'value2' }
await client.hVals('key'); // ['value1', 'value2']
~~~

Source: [0286-redis-node-redis.md](markdown-export/0286-redis-node-redis.md#L120) | Repository: redis/node-redis | Repository URL: https://github.com/redis/node-redis | Markdown source: README.md | SHA: a590372b1b1175f8364f0a1667196fd05ec8ce64 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~typescript
await client.hSet('key', 'field', Buffer.from('value')); // 'OK'
await client.hGetAll(
  commandOptions({ returnBuffers: true }),
  'key'
); // { field: <Buffer 76 61 6c 75 65> }
~~~

Source: [0286-redis-node-redis.md](markdown-export/0286-redis-node-redis.md#L132) | Repository: redis/node-redis | Repository URL: https://github.com/redis/node-redis | Markdown source: README.md | SHA: a590372b1b1175f8364f0a1667196fd05ec8ce64 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~typescript
await client.sendCommand(['SET', 'key', 'value', 'NX']); // 'OK'

await client.sendCommand(['HGETALL', 'key']); // ['key1', 'field1', 'key2', 'field2']
~~~

Source: [0286-redis-node-redis.md](markdown-export/0286-redis-node-redis.md#L142) | Repository: redis/node-redis | Repository URL: https://github.com/redis/node-redis | Markdown source: README.md | SHA: a590372b1b1175f8364f0a1667196fd05ec8ce64 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~typescript
await client.set('another-key', 'another-value');

const [setKeyReply, otherKeyValue] = await client
  .multi()
  .set('key', 'value')
  .get('another-key')
  .exec(); // ['OK', 'another-value']
~~~

Source: [0286-redis-node-redis.md](markdown-export/0286-redis-node-redis.md#L162) | Repository: redis/node-redis | Repository URL: https://github.com/redis/node-redis | Markdown source: README.md | SHA: a590372b1b1175f8364f0a1667196fd05ec8ce64 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~typescript
import { commandOptions } from 'redis';

const blPopPromise = client.blPop(
  commandOptions({ isolated: true }),
  'key',
  0
);

await client.lPush('key', ['1', '2']);

await blPopPromise; // '2'
~~~

Source: [0286-redis-node-redis.md](markdown-export/0286-redis-node-redis.md#L219) | Repository: redis/node-redis | Repository URL: https://github.com/redis/node-redis | Markdown source: README.md | SHA: a590372b1b1175f8364f0a1667196fd05ec8ce64 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~lua
#!lua name=library

redis.register_function {
  function_name = 'add',
  callback = function(keys, args) return redis.call('GET', keys[1]) + args[1] end,
  flags = { 'no-writes' }
}
~~~

Source: [0308-Moya-Moya.md](markdown-export/0308-Moya-Moya.md#L80) | Repository: Moya/Moya | Repository URL: https://github.com/Moya/Moya | Markdown source: Readme.md | SHA: d0be3c5358b5dd14c6b193b02a53694ed76e4f6e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~swift
.package(url: "https://github.com/Moya/Moya.git", .upToNextMajor(from: "15.0.0"))
~~~

Source: [0308-Moya-Moya.md](markdown-export/0308-Moya-Moya.md#L89) | Repository: Moya/Moya | Repository URL: https://github.com/Moya/Moya | Markdown source: Readme.md | SHA: d0be3c5358b5dd14c6b193b02a53694ed76e4f6e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~swift
// swift-tools-version:5.3
import PackageDescription

let package = Package(
    name: "MyPackage",
    products: [
        .library(
            name: "MyPackage",
            targets: ["MyPackage"]),
    ],
    dependencies: [
        .package(url: "https://github.com/Moya/Moya.git", .upToNextMajor(from: "15.0.0"))
    ],
    targets: [
        .target(
            name: "MyPackage",
            dependencies: ["ReactiveMoya"])
    ]
)
~~~

Source: [0308-Moya-Moya.md](markdown-export/0308-Moya-Moya.md#L123) | Repository: Moya/Moya | Repository URL: https://github.com/Moya/Moya | Markdown source: Readme.md | SHA: d0be3c5358b5dd14c6b193b02a53694ed76e4f6e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~rb
pod 'Moya', '~> 15.0'

# or 

pod 'Moya/RxSwift', '~> 15.0'

# or

pod 'Moya/ReactiveSwift', '~> 15.0'

# or

pod 'Moya/Combine', '~> 15.0'
~~~

Source: [0308-Moya-Moya.md](markdown-export/0308-Moya-Moya.md#L203) | Repository: Moya/Moya | Repository URL: https://github.com/Moya/Moya | Markdown source: Readme.md | SHA: d0be3c5358b5dd14c6b193b02a53694ed76e4f6e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~swift
provider = MoyaProvider<GitHub>()
provider.request(.zen) { result in
    switch result {
    case let .success(moyaResponse):
        let data = moyaResponse.data
        let statusCode = moyaResponse.statusCode
        // do something with the response data or statusCode
    case let .failure(error):
        // this means there was a network failure - either the request
        // wasn't sent (connectivity), or no response was received (server
        // timed out).  If the server responds with a 4xx or 5xx error, that
        // will be sent as a ".success"-ful response.
    }
}
~~~

Source: [0308-Moya-Moya.md](markdown-export/0308-Moya-Moya.md#L223) | Repository: Moya/Moya | Repository URL: https://github.com/Moya/Moya | Markdown source: Readme.md | SHA: d0be3c5358b5dd14c6b193b02a53694ed76e4f6e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~swift
provider = MoyaProvider<GitHub>()
provider.request(.userProfile("ashfurrow")) { result in
    // do something with the result
}
~~~

Source: [0310-frappe-charts.md](markdown-export/0310-frappe-charts.md#L96) | Repository: frappe/charts | Repository URL: https://github.com/frappe/charts | Markdown source: README.md | SHA: 97fc45a836ef97d0a5b03e9044f625dfea8fdca5 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~diff
- const chart = new frappe.Chart("#chart", {
+ const chart = new Chart("#chart", {  // or a DOM element,
                                    // new Chart() in case of ES6 module with above usage
    title: "My Awesome Chart",
    data: data,
    type: 'axis-mixed', // or 'bar', 'line', 'scatter', 'pie', 'percentage'
    height: 250,
    colors: ['#7cd6fd', '#743ee2']
})
~~~

Source: [0322-gitleaks-gitleaks.md](markdown-export/0322-gitleaks-gitleaks.md#L272) | Repository: gitleaks/gitleaks | Repository URL: https://github.com/gitleaks/gitleaks | Markdown source: README.md | SHA: 5e92898c087532c32a12557e89ee270698509e2d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~toml
# Title for the gitleaks configuration file.
title = "Gitleaks title"

# Extend the base (this) configuration. When you extend a configuration
# the base rules take precedence over the extended rules. I.e., if there are
# duplicate rules in both the base configuration and the extended configuration
# the base rules will override the extended rules.
# Another thing to know with extending configurations is you can chain together
# multiple configuration files to a depth of 2. Allowlist arrays are appended
# and can contain duplicates.
# useDefault and path can NOT be used at the same time. Choose one.
[extend]
# useDefault will extend the base configuration with the default gitleaks config:
# https://github.com/zricethezav/gitleaks/blob/master/config/gitleaks.toml
useDefault = true
# or you can supply a path to a configuration. Path is relative to where gitleaks
# was invoked, not the location of the base config.
path = "common_config.toml"

# An array of tables that contain information that define instructions
# on how to detect secrets
[[rules]]

# Unique identifier for this rule
id = "awesome-rule-1"

# Short human readable description of the rule.
description = "awesome rule 1"

# Golang regular expression used to detect secrets. Note Golang's regex engine
# does not support lookaheads.
regex = '''one-go-style-regex-for-this-rule'''

# Golang regular expression used to match paths. This can be used as a standalone rule or it can be used
# in conjunction with a valid `regex` entry.
path = '''a-file-path-regex'''

# Array of strings used for metadata and reporting purposes.
tags = ["tag","another tag"]

# Int used to extract secret from regex match and used as the group that will have
# its entropy checked if `entropy` is set.
secretGroup = 3

# Float representing the minimum shannon entropy a regex group must have to be considered a secret.
entropy = 3.5

# Keywords are used for pre-regex check filtering. Rules that contain
# keywords will perform a quick string compare check to make sure the
# keyword(s) are in the content being scanned. Ideally these values should
# either be part of the idenitifer or unique strings specific to the rule's regex
# (introduced in v8.6.0)
keywords = [
  "auth",
  "password",
  "token",
]

# You can include an allowlist table for a single rule to reduce false positives or ignore commits
# with known/rotated secrets
[rules.allowlist]
description = "ignore commit A"
commits = [ "commit-A", "commit-B"]
paths = [
  '''go\.mod''',
  '''go\.sum'''
]
# note: (rule) regexTarget defaults to check the _Secret_ in the finding.
# if regexTarget is not specified then _Secret_ will be used.
# Acceptable values for regexTarget are "match" and "line"
regexTarget = "match"
regexes = [
  '''process''',
  '''getenv''',
]
# note: stopwords targets the extracted secret, not the entire regex match
# like 'regexes' does. (stopwords introduced in 8.8.0)
stopwords = [
  '''client''',
  '''endpoint''',
]


# This is a global allowlist which has a higher order of precedence than rule-specific allowlists.
# If a commit listed in the `commits` field below is encountered then that commit will be skipped and no
# secrets will be detected for said commit. The same logic applies for regexes and paths.
[allowlist]
description = "global allow list"
commits = [ "commit-A", "commit-B", "commit-C"]
paths = [
  '''gitleaks\.toml''',
  '''(.*?)(jpg|gif|doc)'''
]

# note: (global) regexTarget defaults to check the _Secret_ in the finding.
# if regexTarget is not specified then _Secret_ will be used.
# Acceptable values for regexTarget are "match" and "line"
regexTarget = "match"

regexes = [
  '''219-09-9999''',
  '''078-05-1120''',
  '''(9[0-9]{2}|666)-\d{2}-\d{4}''',
]
# note: stopwords targets the extracted secret, not the entire regex match
# like 'regexes' does. (stopwords introduced in 8.8.0)
stopwords = [
  '''client''',
  '''endpoint''',
]
~~~

Source: [0326-motion-canvas-motion-canvas.md](markdown-export/0326-motion-canvas-motion-canvas.md#L97) | Repository: motion-canvas/motion-canvas | Repository URL: https://github.com/motion-canvas/motion-canvas | Markdown source: README.md | SHA: fbcd713f2cc30cbd16b55d8d181a1ac720c2c623 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~diff
  "dependencies": {
-   "@motion-canvas/core": "^3.11.0",
+   "@motion-canvas/core": "file:../motion-canvas/packages/core",
    // ...
  },
~~~

Source: [0331-dropbox-zxcvbn.md](markdown-export/0331-dropbox-zxcvbn.md#L148) | Repository: dropbox/zxcvbn | Repository URL: https://github.com/dropbox/zxcvbn | Markdown source: README.md | SHA: f110a62c0a95608fac6c8c6ceca144d07e16c198 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~coffee
result.guesses            # estimated guesses needed to crack password
result.guesses_log10      # order of magnitude of result.guesses

result.crack_times_seconds # dictionary of back-of-the-envelope crack time
                          # estimations, in seconds, based on a few scenarios:
{
  # online attack on a service that ratelimits password auth attempts.
  online_throttling_100_per_hour

  # online attack on a service that doesn't ratelimit,
  # or where an attacker has outsmarted ratelimiting.
  online_no_throttling_10_per_second

  # offline attack. assumes multiple attackers,
  # proper user-unique salting, and a slow hash function
  # w/ moderate work factor, such as bcrypt, scrypt, PBKDF2.
  offline_slow_hashing_1e4_per_second

  # offline attack with user-unique salting but a fast hash
  # function like SHA-1, SHA-256 or MD5. A wide range of
  # reasonable numbers anywhere from one billion - one trillion
  # guesses per second, depending on number of cores and machines.
  # ballparking at 10B/sec.
  offline_fast_hashing_1e10_per_second
}

result.crack_times_display # same keys as result.crack_times_seconds,
                           # with friendlier display string values:
                           # "less than a second", "3 hours", "centuries", etc.

result.score      # Integer from 0-4 (useful for implementing a strength bar)

  0 # too guessable: risky password. (guesses < 10^3)

  1 # very guessable: protection from throttled online attacks. (guesses < 10^6)

  2 # somewhat guessable: protection from unthrottled online attacks. (guesses < 10^8)

  3 # safely unguessable: moderate protection from offline slow-hash scenario. (guesses < 10^10)

  4 # very unguessable: strong protection from offline slow-hash scenario. (guesses >= 10^10)

result.feedback   # verbal feedback to help choose better passwords. set when score <= 2.

  result.feedback.warning     # explains what's wrong, eg. 'this is a top-10 common password'.
                              # not always set -- sometimes an empty string

  result.feedback.suggestions # a possibly-empty list of suggestions to help choose a less
                              # guessable password. eg. 'Add another word or two'

result.sequence   # the list of patterns that zxcvbn based the
                  # guess calculation on.

result.calc_time  # how long it took zxcvbn to calculate an answer,
                  # in milliseconds.
~~~

Source: [0334-Lissy93-dashy.md](markdown-export/0334-Lissy93-dashy.md#L124) | Repository: Lissy93/dashy | Repository URL: https://github.com/Lissy93/dashy | Markdown source: README.md | SHA: 133e7d16ef91a3b854e5ea9309edd53f23c233fb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~docker
docker run -d \
  -p 4000:80 \
  -v /root/my-local-conf.yml:/app/public/conf.yml \
  --name my-dashboard \
  --restart=always \
  lissy93/dashy:latest
~~~

Source: [0334-Lissy93-dashy.md](markdown-export/0334-Lissy93-dashy.md#L271) | Repository: Lissy93/dashy | Repository URL: https://github.com/Lissy93/dashy | Markdown source: README.md | SHA: 133e7d16ef91a3b854e5ea9309edd53f23c233fb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yaml
appConfig:
  auth:
    users:
    - user: alicia
      hash: 4D1E58C90B3B94BCAD9848ECCACD6D2A8C9FBC5CA913304BBA5CDEAB36FEEFA3
      type: admin
~~~

Source: [0334-Lissy93-dashy.md](markdown-export/0334-Lissy93-dashy.md#L336) | Repository: Lissy93/dashy | Repository URL: https://github.com/Lissy93/dashy | Markdown source: README.md | SHA: 133e7d16ef91a3b854e5ea9309edd53f23c233fb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yaml
  items:
  - title: Plex
    hotkey: 8
    icon: favicon
    description: Media library
    url: https://plex.lab.local
    tags: [ movies, videos, music ]
~~~

Source: [0334-Lissy93-dashy.md](markdown-export/0334-Lissy93-dashy.md#L348) | Repository: Lissy93/dashy | Repository URL: https://github.com/Lissy93/dashy | Markdown source: README.md | SHA: 133e7d16ef91a3b854e5ea9309edd53f23c233fb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yaml
webSearch:
  searchEngine: duckduckgo
  openingMethod: newtab
  searchBangs:
    /r: reddit
    /w: wikipedia
    /s: https://whoogle.local/search?q=
    ':wolf': wolframalpha
    ':so': stackoverflow
    ':git': github
~~~

Source: [0334-Lissy93-dashy.md](markdown-export/0334-Lissy93-dashy.md#L448) | Repository: Lissy93/dashy | Repository URL: https://github.com/Lissy93/dashy | Markdown source: README.md | SHA: 133e7d16ef91a3b854e5ea9309edd53f23c233fb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yaml
pages:
- name: Networking Services
  path: 'networking.yml'
- name: Work Stuff
  path: 'work.yml'
~~~

Source: [0334-Lissy93-dashy.md](markdown-export/0334-Lissy93-dashy.md#L458) | Repository: Lissy93/dashy | Repository URL: https://github.com/Lissy93/dashy | Markdown source: README.md | SHA: 133e7d16ef91a3b854e5ea9309edd53f23c233fb | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yaml
pages:
- name: Getting Started
  path: 'https://snippet.host/tvcw/raw'
- name: Homelab
  path: 'https://snippet.host/tetp/raw'
- name: Browser Startpage
  path: 'https://snippet.host/zcom/raw'
~~~

Source: [0335-edent-SuperTinyIcons.md](markdown-export/0335-edent-SuperTinyIcons.md#L607) | Repository: edent/SuperTinyIcons | Repository URL: https://github.com/edent/SuperTinyIcons | Markdown source: README.md | SHA: 964576116f5af1754e495bd64cdf80abe2f425c9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~svg
<svg xmlns="http://www.w3.org/2000/svg"
aria-label="..." role="img"
viewBox="0 0 512 512"><path
d="m0 0H512V512H0"
fill="#fff"/> ... </svg>
~~~

Source: [0337-skywind3000-kcp.md](markdown-export/0337-skywind3000-kcp.md#L68) | Repository: skywind3000/kcp | Repository URL: https://github.com/skywind3000/kcp | Markdown source: README.md | SHA: 977dd1f48063060d3bef84bb8635de4cf6fc3d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cpp
// 初始化 kcp对象，conv为一个表示会话编号的整数，和tcp的 conv一样，通信双
// 方需保证 conv相同，相互的数据包才能够被认可，user是一个给回调函数的指针
ikcpcb *kcp = ikcp_create(conv, user);
~~~

Source: [0337-skywind3000-kcp.md](markdown-export/0337-skywind3000-kcp.md#L76) | Repository: skywind3000/kcp | Repository URL: https://github.com/skywind3000/kcp | Markdown source: README.md | SHA: 977dd1f48063060d3bef84bb8635de4cf6fc3d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cpp
// KCP的下层协议输出函数，KCP需要发送数据时会调用它
// buf/len 表示缓存和长度
// user指针为 kcp对象创建时传入的值，用于区别多个 KCP对象
int udp_output(const char *buf, int len, ikcpcb *kcp, void *user)
{
  ....
}
// 设置回调函数
kcp->output = udp_output;
~~~

Source: [0337-skywind3000-kcp.md](markdown-export/0337-skywind3000-kcp.md#L90) | Repository: skywind3000/kcp | Repository URL: https://github.com/skywind3000/kcp | Markdown source: README.md | SHA: 977dd1f48063060d3bef84bb8635de4cf6fc3d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cpp
// 以一定频率调用 ikcp_update来更新 kcp状态，并且传入当前时钟（毫秒单位）
// 如 10ms调用一次，或用 ikcp_check确定下次调用 update的时间不必每次调用
ikcp_update(kcp, millisec);
~~~

Source: [0337-skywind3000-kcp.md](markdown-export/0337-skywind3000-kcp.md#L98) | Repository: skywind3000/kcp | Repository URL: https://github.com/skywind3000/kcp | Markdown source: README.md | SHA: 977dd1f48063060d3bef84bb8635de4cf6fc3d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cpp
// 收到一个下层数据包（比如UDP包）时需要调用：
ikcp_input(kcp, received_udp_packet, received_udp_size);
~~~

Source: [0337-skywind3000-kcp.md](markdown-export/0337-skywind3000-kcp.md#L111) | Repository: skywind3000/kcp | Repository URL: https://github.com/skywind3000/kcp | Markdown source: README.md | SHA: 977dd1f48063060d3bef84bb8635de4cf6fc3d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cpp
int ikcp_nodelay(ikcpcb *kcp, int nodelay, int interval, int resend, int nc)
~~~

Source: [0337-skywind3000-kcp.md](markdown-export/0337-skywind3000-kcp.md#L123) | Repository: skywind3000/kcp | Repository URL: https://github.com/skywind3000/kcp | Markdown source: README.md | SHA: 977dd1f48063060d3bef84bb8635de4cf6fc3d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cpp
int ikcp_wndsize(ikcpcb *kcp, int sndwnd, int rcvwnd);
~~~

Source: [0337-skywind3000-kcp.md](markdown-export/0337-skywind3000-kcp.md#L135) | Repository: skywind3000/kcp | Repository URL: https://github.com/skywind3000/kcp | Markdown source: README.md | SHA: 977dd1f48063060d3bef84bb8635de4cf6fc3d7c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cpp
kcp->rx_minrto = 10;
~~~

Source: [0338-marcuswestin-WebViewJavascriptBridge.md](markdown-export/0338-marcuswestin-WebViewJavascriptBridge.md#L39) | Repository: marcuswestin/WebViewJavascriptBridge | Repository URL: https://github.com/marcuswestin/WebViewJavascriptBridge | Markdown source: README.md | SHA: fb14d2ded2f4a5a177e9d0309ca0eb9a7a896ee8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ruby
pod 'WebViewJavascriptBridge', '~> 6.0'
~~~

Source: [0338-marcuswestin-WebViewJavascriptBridge.md](markdown-export/0338-marcuswestin-WebViewJavascriptBridge.md#L61) | Repository: marcuswestin/WebViewJavascriptBridge | Repository URL: https://github.com/marcuswestin/WebViewJavascriptBridge | Markdown source: README.md | SHA: fb14d2ded2f4a5a177e9d0309ca0eb9a7a896ee8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objc
#import "WebViewJavascriptBridge.h"
~~~

Source: [0338-marcuswestin-WebViewJavascriptBridge.md](markdown-export/0338-marcuswestin-WebViewJavascriptBridge.md#L67) | Repository: marcuswestin/WebViewJavascriptBridge | Repository URL: https://github.com/marcuswestin/WebViewJavascriptBridge | Markdown source: README.md | SHA: fb14d2ded2f4a5a177e9d0309ca0eb9a7a896ee8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objc
@property WebViewJavascriptBridge* bridge;
~~~

Source: [0338-marcuswestin-WebViewJavascriptBridge.md](markdown-export/0338-marcuswestin-WebViewJavascriptBridge.md#L73) | Repository: marcuswestin/WebViewJavascriptBridge | Repository URL: https://github.com/marcuswestin/WebViewJavascriptBridge | Markdown source: README.md | SHA: fb14d2ded2f4a5a177e9d0309ca0eb9a7a896ee8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objc
self.bridge = [WebViewJavascriptBridge bridgeForWebView:webView];
~~~

Source: [0338-marcuswestin-WebViewJavascriptBridge.md](markdown-export/0338-marcuswestin-WebViewJavascriptBridge.md#L79) | Repository: marcuswestin/WebViewJavascriptBridge | Repository URL: https://github.com/marcuswestin/WebViewJavascriptBridge | Markdown source: README.md | SHA: fb14d2ded2f4a5a177e9d0309ca0eb9a7a896ee8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objc
[self.bridge registerHandler:@"ObjC Echo" handler:^(id data, WVJBResponseCallback responseCallback) {
	NSLog(@"ObjC Echo called with: %@", data);
	responseCallback(data);
}];
[self.bridge callHandler:@"JS Echo" data:nil responseCallback:^(id responseData) {
	NSLog(@"ObjC received response: %@", responseData);
}];
~~~

Source: [0338-marcuswestin-WebViewJavascriptBridge.md](markdown-export/0338-marcuswestin-WebViewJavascriptBridge.md#L151) | Repository: marcuswestin/WebViewJavascriptBridge | Repository URL: https://github.com/marcuswestin/WebViewJavascriptBridge | Markdown source: README.md | SHA: fb14d2ded2f4a5a177e9d0309ca0eb9a7a896ee8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objc
[WebViewJavascriptBridge bridgeForWebView:webView];
~~~

Source: [0338-marcuswestin-WebViewJavascriptBridge.md](markdown-export/0338-marcuswestin-WebViewJavascriptBridge.md#L161) | Repository: marcuswestin/WebViewJavascriptBridge | Repository URL: https://github.com/marcuswestin/WebViewJavascriptBridge | Markdown source: README.md | SHA: fb14d2ded2f4a5a177e9d0309ca0eb9a7a896ee8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objc
[self.bridge registerHandler:@"getScreenHeight" handler:^(id data, WVJBResponseCallback responseCallback) {
	responseCallback([NSNumber numberWithInt:[UIScreen mainScreen].bounds.size.height]);
}];
[self.bridge registerHandler:@"log" handler:^(id data, WVJBResponseCallback responseCallback) {
	NSLog(@"Log: %@", data);
}];

~~~

Source: [0338-marcuswestin-WebViewJavascriptBridge.md](markdown-export/0338-marcuswestin-WebViewJavascriptBridge.md#L178) | Repository: marcuswestin/WebViewJavascriptBridge | Repository URL: https://github.com/marcuswestin/WebViewJavascriptBridge | Markdown source: README.md | SHA: fb14d2ded2f4a5a177e9d0309ca0eb9a7a896ee8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objc
[self.bridge callHandler:@"showAlert" data:@"Hi from ObjC to JS!"];
[self.bridge callHandler:@"getCurrentPageUrl" data:nil responseCallback:^(id responseData) {
	NSLog(@"Current UIWebView page URL is: %@", responseData);
}];
~~~

Source: [0339-charmbracelet-glow.md](markdown-export/0339-charmbracelet-glow.md#L201) | Repository: charmbracelet/glow | Repository URL: https://github.com/charmbracelet/glow | Markdown source: README.md | SHA: 4862ad2d7fd6d1cf1aeedf8300c51e0f5cd18830 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yaml
# style name or JSON path (default "auto")
style: "light"
# show local files only; no network (TUI-mode only)
local: true
# mouse support (TUI-mode only)
mouse: true
# use pager to display markdown
pager: true
# word-wrap at width
width: 80
~~~

Source: [0341-mxcl-PromiseKit.md](markdown-export/0341-mxcl-PromiseKit.md#L40) | Repository: mxcl/PromiseKit | Repository URL: https://github.com/mxcl/PromiseKit | Markdown source: README.md | SHA: 8688e5856ec597fee0b5dd3a423ae7417487b68a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ruby
use_frameworks!

target "Change Me!" do
  pod "PromiseKit", "~> 8"
end
~~~

Source: [0341-mxcl-PromiseKit.md](markdown-export/0341-mxcl-PromiseKit.md#L96) | Repository: mxcl/PromiseKit | Repository URL: https://github.com/mxcl/PromiseKit | Markdown source: README.md | SHA: 8688e5856ec597fee0b5dd3a423ae7417487b68a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ruby
pod "PromiseKit/MapKit"          # MKDirections().calculate().then { /*…*/ }
pod "PromiseKit/CoreLocation"    # CLLocationManager.requestLocation().then { /*…*/ }
~~~

Source: [0341-mxcl-PromiseKit.md](markdown-export/0341-mxcl-PromiseKit.md#L107) | Repository: mxcl/PromiseKit | Repository URL: https://github.com/mxcl/PromiseKit | Markdown source: README.md | SHA: 8688e5856ec597fee0b5dd3a423ae7417487b68a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ruby
pod "PromiseKit/CorePromise", "~> 8"
~~~

Source: [0351-boltdb-bolt.md](markdown-export/0351-boltdb-bolt.md#L667) | Repository: boltdb/bolt | Repository URL: https://github.com/boltdb/bolt | Markdown source: README.md | SHA: fc2a1e048434a27b79244f50f86ebcf5c0c10444 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~java
String path;
if (android.os.Build.VERSION.SDK_INT >=android.os.Build.VERSION_CODES.LOLLIPOP){
    path = getNoBackupFilesDir().getAbsolutePath();
} else{
    path = getFilesDir().getAbsolutePath();
}
Boltmobiledemo.BoltDB boltDB = Boltmobiledemo.NewBoltDB(path)
~~~

Source: [0351-boltdb-bolt.md](markdown-export/0351-boltdb-bolt.md#L679) | Repository: boltdb/bolt | Repository URL: https://github.com/boltdb/bolt | Markdown source: README.md | SHA: fc2a1e048434a27b79244f50f86ebcf5c0c10444 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objc
- (void)demo {
    NSString* path = [NSSearchPathForDirectoriesInDomains(NSLibraryDirectory,
                                                          NSUserDomainMask,
                                                          YES) objectAtIndex:0];
	GoBoltmobiledemoBoltDB * demo = GoBoltmobiledemoNewBoltDB(path);
	[self addSkipBackupAttributeToItemAtPath:demo.path];
	//Some DB Logic would go here
	[demo close];
}

- (BOOL)addSkipBackupAttributeToItemAtPath:(NSString *) filePathString
{
    NSURL* URL= [NSURL fileURLWithPath: filePathString];
    assert([[NSFileManager defaultManager] fileExistsAtPath: [URL path]]);

    NSError *error = nil;
    BOOL success = [URL setResourceValue: [NSNumber numberWithBool: YES]
                                  forKey: NSURLIsExcludedFromBackupKey error: &error];
    if(!success){
        NSLog(@"Error excluding %@ from backup %@", [URL lastPathComponent], error);
    }
    return success;
}

~~~

Source: [0355-leptos-rs-leptos.md](markdown-export/0355-leptos-rs-leptos.md#L17) | Repository: leptos-rs/leptos | Repository URL: https://github.com/leptos-rs/leptos | Markdown source: README.md | SHA: fc29ea38aefd341bf7c5d482929fbac298e86d71 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~rust
use leptos::*;

#[component]
pub fn SimpleCounter(initial_value: i32) -> impl IntoView {
    // create a reactive signal with the initial value
    let (value, set_value) = create_signal(initial_value);

    // create event handlers for our buttons
    // note that `value` and `set_value` are `Copy`, so it's super easy to move them into closures
    let clear = move |_| set_value(0);
    let decrement = move |_| set_value.update(|value| *value -= 1);
    let increment = move |_| set_value.update(|value| *value += 1);

    // create user interfaces with the declarative `view!` macro
    view! {
        <div>
            <button on:click=clear>Clear</button>
            <button on:click=decrement>-1</button>
            // text nodes can be quoted or unquoted
            <span>"Value: " {value} "!"</span>
            <button on:click=increment>+1</button>
        </div>
    }
}

// we also support a builder syntax rather than the JSX-like `view` macro
#[component]
pub fn SimpleCounterWithBuilder(initial_value: i32) -> impl IntoView {
    use leptos::html::*;

    let (value, set_value) = create_signal(initial_value);
    let clear = move |_| set_value(0);
    let decrement = move |_| set_value.update(|value| *value -= 1);
    let increment = move |_| set_value.update(|value| *value += 1);

    // the `view` macro above expands to this builder syntax
    div().child((
        button().on(ev::click, clear).child("Clear"),
        button().on(ev::click, decrement).child("-1"),
        span().child(("Value: ", value, "!")),
        button().on(ev::click, increment).child("+1")
    ))
}

// Easy to use with Trunk (trunkrs.dev) or with a simple wasm-bindgen setup
pub fn main() {
    mount_to_body(|| view! {
        <SimpleCounter initial_value=3 />
    })
}
~~~

Source: [0355-leptos-rs-leptos.md](markdown-export/0355-leptos-rs-leptos.md#L106) | Repository: leptos-rs/leptos | Repository URL: https://github.com/leptos-rs/leptos | Markdown source: README.md | SHA: fc29ea38aefd341bf7c5d482929fbac298e86d71 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~toml
[toolchain]
channel = "nightly"
targets = ["wasm32-unknown-unknown"]
~~~

Source: [0356-CoderMJLee-MJRefresh.md](markdown-export/0356-CoderMJLee-MJRefresh.md#L125) | Repository: CoderMJLee/MJRefresh | Repository URL: https://github.com/CoderMJLee/MJRefresh | Markdown source: README.md | SHA: 0746fbe71f06d571ae2f7ccd33f813805f23e8c5 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~objc
Base                        Custom
MJRefresh.bundle            MJRefresh.h
MJRefreshConst.h            MJRefreshConst.m
UIScrollView+MJExtension.h  UIScrollView+MJExtension.m
UIScrollView+MJRefresh.h    UIScrollView+MJRefresh.m
UIView+MJExtension.h        UIView+MJExtension.m
~~~

Source: [0361-myliang-x-spreadsheet.md](markdown-export/0361-myliang-x-spreadsheet.md#L181) | Repository: myliang/x-spreadsheet | Repository URL: https://github.com/myliang/x-spreadsheet | Markdown source: readme.md | SHA: cee95cc2c7dab6d7b391809914b1245ee6cc62f1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sheel
git clone https://github.com/myliang/x-spreadsheet.git
cd x-spreadsheet
npm install
npm run dev
~~~

Source: [0373-Powerlevel9k-powerlevel9k.md](markdown-export/0373-Powerlevel9k-powerlevel9k.md#L82) | Repository: Powerlevel9k/powerlevel9k | Repository URL: https://github.com/Powerlevel9k/powerlevel9k | Markdown source: README.md | SHA: 1ddc24006064a0d54cf33da9eb9223a843788b7a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~zsh
POWERLEVEL9K_LEFT_PROMPT_ELEMENTS=(context dir vcs)
POWERLEVEL9K_RIGHT_PROMPT_ELEMENTS=(status root_indicator background_jobs history time)
~~~

Source: [0373-Powerlevel9k-powerlevel9k.md](markdown-export/0373-Powerlevel9k-powerlevel9k.md#L231) | Repository: Powerlevel9k/powerlevel9k | Repository URL: https://github.com/Powerlevel9k/powerlevel9k | Markdown source: README.md | SHA: 1ddc24006064a0d54cf33da9eb9223a843788b7a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~zsh
POWERLEVEL9K_BATTERY_STAGES="▁▂▃▄▅▆▇█"
~~~

Source: [0373-Powerlevel9k-powerlevel9k.md](markdown-export/0373-Powerlevel9k-powerlevel9k.md#L238) | Repository: Powerlevel9k/powerlevel9k | Repository URL: https://github.com/Powerlevel9k/powerlevel9k | Markdown source: README.md | SHA: 1ddc24006064a0d54cf33da9eb9223a843788b7a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~zsh
POWERLEVEL9K_BATTERY_STAGES=($'\u2581 ' $'\u2582 ' $'\u2583 ' $'\u2584 ' $'\u2585 ' $'\u2586 ' $'\u2587 ' $'\u2588 ')
~~~

Source: [0373-Powerlevel9k-powerlevel9k.md](markdown-export/0373-Powerlevel9k-powerlevel9k.md#L244) | Repository: Powerlevel9k/powerlevel9k | Repository URL: https://github.com/Powerlevel9k/powerlevel9k | Markdown source: README.md | SHA: 1ddc24006064a0d54cf33da9eb9223a843788b7a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~zsh
POWERLEVEL9K_BATTERY_STAGES=(
   $'▏    ▏' $'▎    ▏' $'▍    ▏' $'▌    ▏' $'▋    ▏' $'▊    ▏' $'▉    ▏' $'█    ▏'
   $'█▏   ▏' $'█▎   ▏' $'█▍   ▏' $'█▌   ▏' $'█▋   ▏' $'█▊   ▏' $'█▉   ▏' $'██   ▏'
   $'██   ▏' $'██▎  ▏' $'██▍  ▏' $'██▌  ▏' $'██▋  ▏' $'██▊  ▏' $'██▉  ▏' $'███  ▏'
   $'███  ▏' $'███▎ ▏' $'███▍ ▏' $'███▌ ▏' $'███▋ ▏' $'███▊ ▏' $'███▉ ▏' $'████ ▏'
   $'████ ▏' $'████▎▏' $'████▍▏' $'████▌▏' $'████▋▏' $'████▊▏' $'████▉▏' $'█████▏' )
~~~

Source: [0373-Powerlevel9k-powerlevel9k.md](markdown-export/0373-Powerlevel9k-powerlevel9k.md#L258) | Repository: Powerlevel9k/powerlevel9k | Repository URL: https://github.com/Powerlevel9k/powerlevel9k | Markdown source: README.md | SHA: 1ddc24006064a0d54cf33da9eb9223a843788b7a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~zsh
POWERLEVEL9K_BATTERY_LEVEL_BACKGROUND=(red1 orangered1 darkorange orange1 gold1 yellow1 yellow2 greenyellow chartreuse1 chartreuse2 green1)
~~~

Source: [0373-Powerlevel9k-powerlevel9k.md](markdown-export/0373-Powerlevel9k-powerlevel9k.md#L303) | Repository: Powerlevel9k/powerlevel9k | Repository URL: https://github.com/Powerlevel9k/powerlevel9k | Markdown source: README.md | SHA: 1ddc24006064a0d54cf33da9eb9223a843788b7a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~zsh
POWERLEVEL9K_LEFT_PROMPT_ELEMENTS=(context time battery dir vcs virtualenv custom_wifi_signal)
POWERLEVEL9K_CUSTOM_WIFI_SIGNAL="echo signal: \$(nmcli device wifi | grep yes | awk '{print \$8}')"
POWERLEVEL9K_CUSTOM_WIFI_SIGNAL_BACKGROUND="blue"
POWERLEVEL9K_CUSTOM_WIFI_SIGNAL_FOREGROUND="yellow"
~~~

Source: [0373-Powerlevel9k-powerlevel9k.md](markdown-export/0373-Powerlevel9k-powerlevel9k.md#L313) | Repository: Powerlevel9k/powerlevel9k | Repository URL: https://github.com/Powerlevel9k/powerlevel9k | Markdown source: README.md | SHA: 1ddc24006064a0d54cf33da9eb9223a843788b7a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~zsh
zsh_wifi_signal(){
    local signal=$(nmcli device wifi | grep yes | awk '{print $8}')
    local color='%F{yellow}'
    [[ $signal -gt 75 ]] && color='%F{green}'
    [[ $signal -lt 50 ]] && color='%F{red}'
    echo -n "%{$color%}\uf230  $signal%{%f%}" # \uf230 is 
}

POWERLEVEL9K_CUSTOM_WIFI_SIGNAL="zsh_wifi_signal"
POWERLEVEL9K_LEFT_PROMPT_ELEMENTS=(context time battery dir vcs virtualenv custom_wifi_signal)
~~~

Source: [0390-nodesource-distributions.md](markdown-export/0390-nodesource-distributions.md#L299) | Repository: nodesource/distributions | Repository URL: https://github.com/nodesource/distributions | Markdown source: README.md | SHA: db201daf18f2832b6b98fae378ca863b15f98244 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~text
yum install gcc-c++ make
# or: yum groupinstall 'Development Tools'
~~~

Source: [0395-thomaspark-bootswatch.md](markdown-export/0395-thomaspark-bootswatch.md#L40) | Repository: thomaspark/bootswatch | Repository URL: https://github.com/thomaspark/bootswatch | Markdown source: README.md | SHA: 9f507a97d052097b5f4e2b3566b47e44f2790283 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~scss
// Your variable overrides go here, e.g.:
// $h1-font-size: 3rem;

@import "~bootswatch/dist/[theme]/variables";
@import "~bootstrap/scss/bootstrap";
@import "~bootswatch/dist/[theme]/bootswatch";
~~~

Source: [0395-thomaspark-bootswatch.md](markdown-export/0395-thomaspark-bootswatch.md#L86) | Repository: thomaspark/bootswatch | Repository URL: https://github.com/thomaspark/bootswatch | Markdown source: README.md | SHA: 9f507a97d052097b5f4e2b3566b47e44f2790283 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ruby
gem "bootswatch", github: "thomaspark/bootswatch"
~~~

Source: [0395-thomaspark-bootswatch.md](markdown-export/0395-thomaspark-bootswatch.md#L96) | Repository: thomaspark/bootswatch | Repository URL: https://github.com/thomaspark/bootswatch | Markdown source: README.md | SHA: 9f507a97d052097b5f4e2b3566b47e44f2790283 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ruby
Rails.application.config.assets.paths += Gem.loaded_specs["bootswatch"].load_paths
~~~

Source: [0395-thomaspark-bootswatch.md](markdown-export/0395-thomaspark-bootswatch.md#L102) | Repository: thomaspark/bootswatch | Repository URL: https://github.com/thomaspark/bootswatch | Markdown source: README.md | SHA: 9f507a97d052097b5f4e2b3566b47e44f2790283 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~scss
@import "[theme]/variables";
@import "~bootstrap/scss/bootstrap";
@import "[theme]/bootswatch";
~~~

Source: [0400-marcuswestin-WebViewJavascriptBridge.md](markdown-export/0400-marcuswestin-WebViewJavascriptBridge.md#L39) | Repository: marcuswestin/WebViewJavascriptBridge | Repository URL: https://github.com/marcuswestin/WebViewJavascriptBridge | Markdown source: README.md | SHA: fb14d2ded2f4a5a177e9d0309ca0eb9a7a896ee8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ruby
pod 'WebViewJavascriptBridge', '~> 6.0'
~~~

Source: [0408-aleju-imgaug.md](markdown-export/0408-aleju-imgaug.md#L1221) | Repository: aleju/imgaug | Repository URL: https://github.com/aleju/imgaug | Markdown source: README.md | SHA: 4fe9ea4dc131b5705ae575150f931d514bf49317 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~latex
@misc{imgaug,
  author = {Jung, Alexander B.
            and Wada, Kentaro
            and Crall, Jon
            and Tanaka, Satoshi
            and Graving, Jake
            and Reinders, Christoph
            and Yadav, Sarthak
            and Banerjee, Joy
            and Vecsei, Gábor
            and Kraft, Adam
            and Rui, Zheng
            and Borovec, Jirka
            and Vallentin, Christian
            and Zhydenko, Semen
            and Pfeiffer, Kilian
            and Cook, Ben
            and Fernández, Ismael
            and De Rainville, François-Michel
            and Weng, Chi-Hung
            and Ayala-Acevedo, Abner
            and Meudec, Raphael
            and Laporte, Matias
            and others},
  title = {{imgaug}},
  howpublished = {\url{https://github.com/aleju/imgaug}},
  year = {2020},
  note = {Online; accessed 01-Feb-2020}
}
~~~

Source: [0411-boltdb-bolt.md](markdown-export/0411-boltdb-bolt.md#L667) | Repository: boltdb/bolt | Repository URL: https://github.com/boltdb/bolt | Markdown source: README.md | SHA: fc2a1e048434a27b79244f50f86ebcf5c0c10444 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~java
String path;
if (android.os.Build.VERSION.SDK_INT >=android.os.Build.VERSION_CODES.LOLLIPOP){
    path = getNoBackupFilesDir().getAbsolutePath();
} else{
    path = getFilesDir().getAbsolutePath();
}
Boltmobiledemo.BoltDB boltDB = Boltmobiledemo.NewBoltDB(path)
~~~

Source: [0413-arc53-DocsGPT.md](markdown-export/0413-arc53-DocsGPT.md#L136) | Repository: arc53/DocsGPT | Repository URL: https://github.com/arc53/DocsGPT | Markdown source: README.md | SHA: f1b864d72094e5474cf9498c04c3d1707d7f1a3c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~commandline
python -m venv venv
. venv/bin/activate
~~~

Source: [0413-arc53-DocsGPT.md](markdown-export/0413-arc53-DocsGPT.md#L143) | Repository: arc53/DocsGPT | Repository URL: https://github.com/arc53/DocsGPT | Markdown source: README.md | SHA: f1b864d72094e5474cf9498c04c3d1707d7f1a3c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~commandline
python -m venv venv
 venv/Scripts/activate
~~~

Source: [0413-arc53-DocsGPT.md](markdown-export/0413-arc53-DocsGPT.md#L151) | Repository: arc53/DocsGPT | Repository URL: https://github.com/arc53/DocsGPT | Markdown source: README.md | SHA: f1b864d72094e5474cf9498c04c3d1707d7f1a3c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~commandline
wget https://d3dg1063dc54p9.cloudfront.net/models/embeddings/mpnet-base-v2.zip
unzip mpnet-base-v2.zip -d model
rm mpnet-base-v2.zip

4. Change to the `application/` subdir by the command `cd application/` and install dependencies for the backend:

```commandline
pip install -r requirements.txt
~~~

Source: [0413-arc53-DocsGPT.md](markdown-export/0413-arc53-DocsGPT.md#L173) | Repository: arc53/DocsGPT | Repository URL: https://github.com/arc53/DocsGPT | Markdown source: README.md | SHA: f1b864d72094e5474cf9498c04c3d1707d7f1a3c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~commandline
npm install husky -g
npm install vite -g
~~~

Source: [0417-showdownjs-showdown.md](markdown-export/0417-showdownjs-showdown.md#L235) | Repository: showdownjs/showdown | Repository URL: https://github.com/showdownjs/showdown | Markdown source: README.md | SHA: 4d858ae09ec38c6f86ac5466b9175ac13f3bde6e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~md
# foo
~~~

Source: [0417-showdownjs-showdown.md](markdown-export/0417-showdownjs-showdown.md#L255) | Repository: showdownjs/showdown | Repository URL: https://github.com/showdownjs/showdown | Markdown source: README.md | SHA: 4d858ae09ec38c6f86ac5466b9175ac13f3bde6e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~md
some text www.google.com
~~~

Source: [0417-showdownjs-showdown.md](markdown-export/0417-showdownjs-showdown.md#L271) | Repository: showdownjs/showdown | Repository URL: https://github.com/showdownjs/showdown | Markdown source: README.md | SHA: 4d858ae09ec38c6f86ac5466b9175ac13f3bde6e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~md
some text with__underscores__in middle
~~~

Source: [0418-ppy-osu.md](markdown-export/0418-ppy-osu.md#L105) | Repository: ppy/osu | Repository URL: https://github.com/ppy/osu | Markdown source: README.md | SHA: d7e710f3927fcd605db867d371f12058921f2cf1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps
UseLocalFramework.ps1
UseLocalResources.ps1
~~~

Source: [0418-ppy-osu.md](markdown-export/0418-ppy-osu.md#L112) | Repository: ppy/osu | Repository URL: https://github.com/ppy/osu | Markdown source: README.md | SHA: d7e710f3927fcd605db867d371f12058921f2cf1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps
UseLocalFramework.sh
UseLocalResources.sh
~~~

Source: [0424-myliang-x-spreadsheet.md](markdown-export/0424-myliang-x-spreadsheet.md#L181) | Repository: myliang/x-spreadsheet | Repository URL: https://github.com/myliang/x-spreadsheet | Markdown source: readme.md | SHA: cee95cc2c7dab6d7b391809914b1245ee6cc62f1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sheel
git clone https://github.com/myliang/x-spreadsheet.git
cd x-spreadsheet
npm install
npm run dev
~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L35) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~xml
<?xml version="1.0" encoding="utf-8"?>
<fade xmlns:android="http://schemas.android.com/apk/res/"
    android:duration="1000"/>

~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L44) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~xml
<?xml version="1.0" encoding="utf-8"?>
<slide xmlns:android="http://schemas.android.com/apk/res/"
    android:duration="1000"/>

~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L55) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~java
	@Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_transition);
        setupWindowAnimations();
    }

    private void setupWindowAnimations() {
        Slide slide = TransitionInflater.from(this).inflateTransition(R.transition.activity_slide);
        getWindow().setExitTransition(slide);
    }

~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L72) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~java
	@Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_transition);
        setupWindowAnimations();
    }

    private void setupWindowAnimations() {
        Fade fade = TransitionInflater.from(this).inflateTransition(R.transition.activity_fade);
        getWindow().setEnterTransition(fade);
    }

~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L91) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~java
	@Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_transition);
        setupWindowAnimations();
    }

    private void setupWindowAnimations() {
        Slide slide = new Slide();
        slide.setDuration(1000);
        getWindow().setExitTransition(slide);
    }

~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L109) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~java
	@Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_transition);
        setupWindowAnimations();
    }

    private void setupWindowAnimations() {
        Fade fade = new Fade();
        fade.setDuration(1000);
        getWindow().setEnterTransition(fade);
    }

~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L153) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~java
	@Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_transition);
        setupWindowAnimations();
    }

    private void setupWindowAnimations() {
        Fade fade = new Fade();
        fade.setDuration(1000);
        getWindow().setEnterTransition(fade);
        
        Slide slide = new Slide();
        slide.setDuration(1000);
        getWindow().setReturnTransition(slide);        
    }

~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L202) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~xml
<style name="MaterialAnimations" parent="@style/Theme.AppCompat.Light.NoActionBar">
    ...
    <item name="android:windowContentTransitions">true</item
    ...
</style>
~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L212) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~xml
<style name="MaterialAnimations" parent="@style/Theme.AppCompat.Light.NoActionBar">
    ...
    <!-- specify enter and exit transitions -->
    <item name="android:windowEnterTransition">@transition/explode</item>
    <item name="android:windowExitTransition">@transition/explode</item>

    <!-- specify shared element transitions -->
    <item name="android:windowSharedElementEnterTransition">@transition/changebounds</item>
    <item name="android:windowSharedElementExitTransition">@transition/changebounds</item>
    ...
</style>
~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L234) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~xml
<ImageView
        android:id="@+id/small_blue_icon"
        style="@style/MaterialAnimations.Icon.Small"
        android:src="@drawable/circle"
        android:transitionName="@string/blue_name" />
~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L244) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~xml
<ImageView
        android:id="@+id/big_blue_icon"
        style="@style/MaterialAnimations.Icon.Big"
        android:src="@drawable/circle"
        android:transitionName="@string/blue_name" />
~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L258) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~java

blueIconImageView.setOnClickListener(new View.OnClickListener() {
    @Override
    public void onClick(View v) {
        Intent i = new Intent(MainActivity.this, SharedElementActivity.class);

        View sharedView = blueIconImageView;
        String transitionName = getString(R.string.blue_name);

        ActivityOptions transitionActivityOptions = ActivityOptions.makeSceneTransitionAnimation(MainActivity.this, sharedView, transitionName);
        startActivity(i, transitionActivityOptions.toBundle());
    }
});

~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L292) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~xml
<style name="MaterialAnimations" parent="@style/Theme.AppCompat.Light.NoActionBar">
    ...
    <item name="android:windowContentTransitions">true</item>
    ...
</style>
~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L304) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~xml
<ImageView
        android:id="@+id/small_blue_icon"
        style="@style/MaterialAnimations.Icon.Small"
        android:src="@drawable/circle"
        android:transitionName="@string/blue_name" />
~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L314) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~xml
<ImageView
        android:id="@+id/big_blue_icon"
        style="@style/MaterialAnimations.Icon.Big"
        android:src="@drawable/circle"
        android:transitionName="@string/blue_name" />
~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L326) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~java
FragmentB fragmentB = FragmentB.newInstance(sample);

// Defines enter transition for all fragment views
Slide slideTransition = new Slide(Gravity.RIGHT);
slideTransition.setDuration(1000);
sharedElementFragment2.setEnterTransition(slideTransition);

// Defines enter transition only for shared element
ChangeBounds changeBoundsTransition = TransitionInflater.from(this).inflateTransition(R.transition.change_bounds);
fragmentB.setSharedElementEnterTransition(changeBoundsTransition);

getFragmentManager().beginTransaction()
        .replace(R.id.content, fragmentB)
        .addSharedElement(blueView, getString(R.string.blue_name))
        .commit();
~~~

Source: [0435-lgvalle-Material-Animations.md](markdown-export/0435-lgvalle-Material-Animations.md#L359) | Repository: lgvalle/Material-Animations | Repository URL: https://github.com/lgvalle/Material-Animations | Markdown source: README.md | SHA: 950e7c8372e7a3ee6b9e9c226eb6e4b3350e5fd3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~java
FragmentB fragmentB = FragmentB.newInstance(sample);

// Defines enter transition for all fragment views
Slide slideTransition = new Slide(Gravity.RIGHT);
slideTransition.setDuration(1000);
sharedElementFragment2.setEnterTransition(slideTransition);

// Defines enter transition only for shared element
ChangeBounds changeBoundsTransition = TransitionInflater.from(this).inflateTransition(R.transition.change_bounds);
fragmentB.setSharedElementEnterTransition(changeBoundsTransition);

// Prevent transitions for overlapping
fragmentB.setAllowEnterTransitionOverlap(overlap);
fragmentB.setAllowReturnTransitionOverlap(overlap);

getFragmentManager().beginTransaction()
        .replace(R.id.content, fragmentB)
        .addSharedElement(blueView, getString(R.string.blue_name))
        .commit();
~~~

Source: [0436-zalmoxisus-redux-devtools-extension.md](markdown-export/0436-zalmoxisus-redux-devtools-extension.md#L40) | Repository: zalmoxisus/redux-devtools-extension | Repository URL: https://github.com/zalmoxisus/redux-devtools-extension | Markdown source: README.md | SHA: 77fe0aacc2d763736bcd489a1c5459ef07d97f5c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~diff
 const store = createStore(
   reducer, /* preloadedState, */
+  window.__REDUX_DEVTOOLS_EXTENSION__ && window.__REDUX_DEVTOOLS_EXTENSION__()
 );
~~~

Source: [0436-zalmoxisus-redux-devtools-extension.md](markdown-export/0436-zalmoxisus-redux-devtools-extension.md#L60) | Repository: zalmoxisus/redux-devtools-extension | Repository URL: https://github.com/zalmoxisus/redux-devtools-extension | Markdown source: README.md | SHA: 77fe0aacc2d763736bcd489a1c5459ef07d97f5c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~diff
+ /* eslint-disable no-underscore-dangle */
  const store = createStore(
   reducer, /* preloadedState, */
   window.__REDUX_DEVTOOLS_EXTENSION__ && window.__REDUX_DEVTOOLS_EXTENSION__()
  );
+ /* eslint-enable */
~~~

Source: [0436-zalmoxisus-redux-devtools-extension.md](markdown-export/0436-zalmoxisus-redux-devtools-extension.md#L75) | Repository: zalmoxisus/redux-devtools-extension | Repository URL: https://github.com/zalmoxisus/redux-devtools-extension | Markdown source: README.md | SHA: 77fe0aacc2d763736bcd489a1c5459ef07d97f5c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~diff
  import { createStore, applyMiddleware, compose } from 'redux';

+ const composeEnhancers = window.__REDUX_DEVTOOLS_EXTENSION_COMPOSE__ || compose;
+ const store = createStore(reducer, /* preloadedState, */ composeEnhancers(
- const store = createStore(reducer, /* preloadedState, */ compose(
    applyMiddleware(...middleware)
  ));
~~~

Source: [0450-trimstray-nginx-admins-handbook.md](markdown-export/0450-trimstray-nginx-admins-handbook.md#L650) | Repository: trimstray/nginx-admins-handbook | Repository URL: https://github.com/trimstray/nginx-admins-handbook | Markdown source: README.md | SHA: 00e208377810edeffbbec796f93abd0c59a043c3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~diff
+ Security is important for ethical reasons. Compliance is important for legal reasons.
+ The key to workplace contentment is understanding they are unrelated to each other.
+ Both are important, but one does not lead to the other (compliance != security).
author: unknown

+ Security is always needed, no matter what type of website it is. It can be static HTML
+ or fully dynamic, an attacker can still inject hostile content into the page in transit
+ to attack the user.
author: Scott Helme

+ Don’t enable older deprecated protocols just because Karen in Florida is still using
+ a PC that she bought back in 2001.
author: thisinterestsmeblog
~~~

Source: [0450-trimstray-nginx-admins-handbook.md](markdown-export/0450-trimstray-nginx-admins-handbook.md#L1398) | Repository: trimstray/nginx-admins-handbook | Repository URL: https://github.com/trimstray/nginx-admins-handbook | Markdown source: README.md | SHA: 00e208377810edeffbbec796f93abd0c59a043c3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~nginx
server {

  server_name example.com example.org;

  ... # other directives

}
~~~

Source: [0463-dotnet-efcore.md](markdown-export/0463-dotnet-efcore.md#L36) | Repository: dotnet/efcore | Repository URL: https://github.com/dotnet/efcore | Markdown source: README.md | SHA: 45b542dcdf5a4a294637e354d9f90bdda1a77fa1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cs
using var db = new BloggingContext();

// Inserting data into the database
db.Add(new Blog { Url = "http://blogs.msdn.com/adonet" });
db.SaveChanges();

// Querying
var blog = db.Blogs
    .OrderBy(b => b.BlogId)
    .First();

// Updating
blog.Url = "https://devblogs.microsoft.com/dotnet";
blog.Posts.Add(
    new Post
    {
        Title = "Hello World",
        Content = "I wrote an app using EF Core!"
    });
db.SaveChanges();

// Deleting
db.Remove(blog);
db.SaveChanges();
~~~

Source: [0463-dotnet-efcore.md](markdown-export/0463-dotnet-efcore.md#L99) | Repository: dotnet/efcore | Repository URL: https://github.com/dotnet/efcore | Markdown source: README.md | SHA: 45b542dcdf5a4a294637e354d9f90bdda1a77fa1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cs
using var connection = new SqliteConnection("Data Source=Blogs.db");
connection.Open();

using var command = connection.CreateCommand();
command.CommandText = "SELECT Url FROM Blogs";

using var reader = command.ExecuteReader();
while (reader.Read())
{
    var url = reader.GetString(0);
}
~~~

Source: [0466-charmbracelet-vhs.md](markdown-export/0466-charmbracelet-vhs.md#L36) | Repository: charmbracelet/vhs | Repository URL: https://github.com/charmbracelet/vhs | Markdown source: README.md | SHA: e56e040aa7c91d231c8c26c415241599a233c749 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~elixir
# Where should we write the GIF?
Output demo.gif

# Set up a 1200x600 terminal with 46px font.
Set FontSize 46
Set Width 1200
Set Height 600

# Type a command in the terminal.
Type "echo 'Welcome to VHS!'"

# Pause for dramatic effect...
Sleep 500ms

# Run the command by pressing enter.
Enter

# Admire the output for a bit.
Sleep 5s
~~~

Source: [0466-charmbracelet-vhs.md](markdown-export/0466-charmbracelet-vhs.md#L226) | Repository: charmbracelet/vhs | Repository URL: https://github.com/charmbracelet/vhs | Markdown source: README.md | SHA: e56e040aa7c91d231c8c26c415241599a233c749 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~elixir
Output out.gif
Output out.mp4
Output out.webm
Output frames/ # a directory of frames as a PNG sequence
~~~

Source: [0466-charmbracelet-vhs.md](markdown-export/0466-charmbracelet-vhs.md#L242) | Repository: charmbracelet/vhs | Repository URL: https://github.com/charmbracelet/vhs | Markdown source: README.md | SHA: e56e040aa7c91d231c8c26c415241599a233c749 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~elixir
# A tape file that requires gum and glow to be in the $PATH
Require gum
Require glow
~~~

Source: [0466-charmbracelet-vhs.md](markdown-export/0466-charmbracelet-vhs.md#L261) | Repository: charmbracelet/vhs | Repository URL: https://github.com/charmbracelet/vhs | Markdown source: README.md | SHA: e56e040aa7c91d231c8c26c415241599a233c749 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~elixir
Set Shell fish
~~~

Source: [0466-charmbracelet-vhs.md](markdown-export/0466-charmbracelet-vhs.md#L269) | Repository: charmbracelet/vhs | Repository URL: https://github.com/charmbracelet/vhs | Markdown source: README.md | SHA: e56e040aa7c91d231c8c26c415241599a233c749 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~elixir
Set FontSize 10
Set FontSize 20
Set FontSize 40
~~~

Source: [0466-charmbracelet-vhs.md](markdown-export/0466-charmbracelet-vhs.md#L297) | Repository: charmbracelet/vhs | Repository URL: https://github.com/charmbracelet/vhs | Markdown source: README.md | SHA: e56e040aa7c91d231c8c26c415241599a233c749 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~elixir
Set FontFamily "Monoflow"
~~~

Source: [0466-charmbracelet-vhs.md](markdown-export/0466-charmbracelet-vhs.md#L311) | Repository: charmbracelet/vhs | Repository URL: https://github.com/charmbracelet/vhs | Markdown source: README.md | SHA: e56e040aa7c91d231c8c26c415241599a233c749 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~elixir
Set Width 300
~~~

Source: [0466-charmbracelet-vhs.md](markdown-export/0466-charmbracelet-vhs.md#L325) | Repository: charmbracelet/vhs | Repository URL: https://github.com/charmbracelet/vhs | Markdown source: README.md | SHA: e56e040aa7c91d231c8c26c415241599a233c749 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~elixir
Set Height 1000
~~~

Source: [0466-charmbracelet-vhs.md](markdown-export/0466-charmbracelet-vhs.md#L339) | Repository: charmbracelet/vhs | Repository URL: https://github.com/charmbracelet/vhs | Markdown source: README.md | SHA: e56e040aa7c91d231c8c26c415241599a233c749 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~elixir
Set LetterSpacing 20
~~~

Source: [0466-charmbracelet-vhs.md](markdown-export/0466-charmbracelet-vhs.md#L353) | Repository: charmbracelet/vhs | Repository URL: https://github.com/charmbracelet/vhs | Markdown source: README.md | SHA: e56e040aa7c91d231c8c26c415241599a233c749 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~elixir
Set LineHeight 1.8
~~~

Source: [0468-marko-js-marko.md](markdown-export/0468-marko-js-marko.md#L30) | Repository: marko-js/marko | Repository URL: https://github.com/marko-js/marko | Markdown source: README.md | SHA: d3408f98179d270a4d423b163484eed6bfc07a45 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~marko
class {
  onCreate() {
    this.state = { count: 0 };
  }
  increment() {
    this.state.count++;
  }
}

style {
  .count {
    color: #09c;
    font-size: 3em;
  }
  .press-me {
    padding: 0.5em;
  }
}

<output.count>
  ${state.count}
</output>
<button.press-me on-click('increment')>
  Press me!
</button>
~~~

Source: [0468-marko-js-marko.md](markdown-export/0468-marko-js-marko.md#L68) | Repository: marko-js/marko | Repository URL: https://github.com/marko-js/marko | Markdown source: README.md | SHA: d3408f98179d270a4d423b163484eed6bfc07a45 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~marko
<output.count>
  ${state.count}
</output>
<button.press-me on-click('increment')>
  Press me!
</button>
~~~

Source: [0468-marko-js-marko.md](markdown-export/0468-marko-js-marko.md#L110) | Repository: marko-js/marko | Repository URL: https://github.com/marko-js/marko | Markdown source: README.md | SHA: d3408f98179d270a4d423b163484eed6bfc07a45 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~marko
ul.example-list
  for|color| of=[a, b, c]
    li -- ${color}
~~~

Source: [0468-marko-js-marko.md](markdown-export/0468-marko-js-marko.md#L118) | Repository: marko-js/marko | Repository URL: https://github.com/marko-js/marko | Markdown source: README.md | SHA: d3408f98179d270a4d423b163484eed6bfc07a45 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~marko
<ul class="example-list">
  <for|color| of=[a, b, c]>
    <li>${color}</li>
  </for>
</ul>
~~~

Source: [0470-nodesource-distributions.md](markdown-export/0470-nodesource-distributions.md#L299) | Repository: nodesource/distributions | Repository URL: https://github.com/nodesource/distributions | Markdown source: README.md | SHA: db201daf18f2832b6b98fae378ca863b15f98244 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~text
yum install gcc-c++ make
# or: yum groupinstall 'Development Tools'
~~~

Source: [0472-ShangtongZhang-reinforcement-learning-an-introduction.md](markdown-export/0472-ShangtongZhang-reinforcement-learning-an-introduction.md#L3) | Repository: ShangtongZhang/reinforcement-learning-an-introduction | Repository URL: https://github.com/ShangtongZhang/reinforcement-learning-an-introduction | Markdown source: README.md | SHA: fcc6b4a63a5718504bcebb9a0d7488b80d1c97cc | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~diff
@@ I am looking for self-motivated students interested in RL at different levels! @@
@@ Visit https://shangtongzhang.github.io/people/ for more details. @@
~~~

Source: [0472-ShangtongZhang-reinforcement-learning-an-introduction.md](markdown-export/0472-ShangtongZhang-reinforcement-learning-an-introduction.md#L102) | Repository: ShangtongZhang/reinforcement-learning-an-introduction | Repository URL: https://github.com/ShangtongZhang/reinforcement-learning-an-introduction | Markdown source: README.md | SHA: fcc6b4a63a5718504bcebb9a0d7488b80d1c97cc | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~commandline
python any_file_you_want.py
~~~

Source: [0474-cobiwave-simplefolio.md](markdown-export/0474-cobiwave-simplefolio.md#L319) | Repository: cobiwave/simplefolio | Repository URL: https://github.com/cobiwave/simplefolio | Markdown source: README.md | SHA: 2028d8528dad0edde039e03ad88e5dade197ba55 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~scss
// Default values
$main-color: #02aab0;
$secondary-color: #00cdac;
~~~

Source: [0487-facebookarchive-stetho.md](markdown-export/0487-facebookarchive-stetho.md#L17) | Repository: facebookarchive/stetho | Repository URL: https://github.com/facebookarchive/stetho | Markdown source: README.md | SHA: 87dcd72d193c77f94930bad15adf93c6aace4a55 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~groovy
implementation 'com.facebook.stetho:stetho:1.6.0'
~~~

Source: [0487-facebookarchive-stetho.md](markdown-export/0487-facebookarchive-stetho.md#L31) | Repository: facebookarchive/stetho | Repository URL: https://github.com/facebookarchive/stetho | Markdown source: README.md | SHA: 87dcd72d193c77f94930bad15adf93c6aace4a55 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~groovy
implementation 'com.facebook.stetho:stetho-okhttp3:1.6.0'
~~~

Source: [0487-facebookarchive-stetho.md](markdown-export/0487-facebookarchive-stetho.md#L35) | Repository: facebookarchive/stetho | Repository URL: https://github.com/facebookarchive/stetho | Markdown source: README.md | SHA: 87dcd72d193c77f94930bad15adf93c6aace4a55 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~groovy
implementation 'com.facebook.stetho:stetho-urlconnection:1.6.0'
~~~

Source: [0487-facebookarchive-stetho.md](markdown-export/0487-facebookarchive-stetho.md#L41) | Repository: facebookarchive/stetho | Repository URL: https://github.com/facebookarchive/stetho | Markdown source: README.md | SHA: 87dcd72d193c77f94930bad15adf93c6aace4a55 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~groovy
implementation 'com.facebook.stetho:stetho-js-rhino:1.6.0'
~~~

Source: [0488-capistrano-capistrano.md](markdown-export/0488-capistrano-capistrano.md#L19) | Repository: capistrano/capistrano | Repository URL: https://github.com/capistrano/capistrano | Markdown source: README.md | SHA: 8d28a4a26e237f5fb30930cb8c0cf70d9daef15b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ruby
task :restart_sidekiq do
  on roles(:worker) do
    execute :service, "sidekiq restart"
  end
end
after "deploy:published", "restart_sidekiq"
~~~

Source: [0508-dotnet-efcore.md](markdown-export/0508-dotnet-efcore.md#L36) | Repository: dotnet/efcore | Repository URL: https://github.com/dotnet/efcore | Markdown source: README.md | SHA: 45b542dcdf5a4a294637e354d9f90bdda1a77fa1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cs
using var db = new BloggingContext();

// Inserting data into the database
db.Add(new Blog { Url = "http://blogs.msdn.com/adonet" });
db.SaveChanges();

// Querying
var blog = db.Blogs
    .OrderBy(b => b.BlogId)
    .First();

// Updating
blog.Url = "https://devblogs.microsoft.com/dotnet";
blog.Posts.Add(
    new Post
    {
        Title = "Hello World",
        Content = "I wrote an app using EF Core!"
    });
db.SaveChanges();

// Deleting
db.Remove(blog);
db.SaveChanges();
~~~

Source: [0508-dotnet-efcore.md](markdown-export/0508-dotnet-efcore.md#L99) | Repository: dotnet/efcore | Repository URL: https://github.com/dotnet/efcore | Markdown source: README.md | SHA: 45b542dcdf5a4a294637e354d9f90bdda1a77fa1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cs
using var connection = new SqliteConnection("Data Source=Blogs.db");
connection.Open();

using var command = connection.CreateCommand();
command.CommandText = "SELECT Url FROM Blogs";

using var reader = command.ExecuteReader();
while (reader.Read())
{
    var url = reader.GetString(0);
}
~~~

Source: [0511-albumentations-team-albumentations.md](markdown-export/0511-albumentations-team-albumentations.md#L284) | Repository: albumentations-team/albumentations | Repository URL: https://github.com/albumentations-team/albumentations | Markdown source: README.md | SHA: 0d91686135e5c0af332277042ff8d2172b7b2d6b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bibtex
@Article{info11020125,
    AUTHOR = {Buslaev, Alexander and Iglovikov, Vladimir I. and Khvedchenya, Eugene and Parinov, Alex and Druzhinin, Mikhail and Kalinin, Alexandr A.},
    TITLE = {Albumentations: Fast and Flexible Image Augmentations},
    JOURNAL = {Information},
    VOLUME = {11},
    YEAR = {2020},
    NUMBER = {2},
    ARTICLE-NUMBER = {125},
    URL = {https://www.mdpi.com/2078-2489/11/2/125},
    ISSN = {2078-2489},
    DOI = {10.3390/info11020125}
}
~~~

Source: [0517-marko-js-marko.md](markdown-export/0517-marko-js-marko.md#L30) | Repository: marko-js/marko | Repository URL: https://github.com/marko-js/marko | Markdown source: README.md | SHA: d3408f98179d270a4d423b163484eed6bfc07a45 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~marko
class {
  onCreate() {
    this.state = { count: 0 };
  }
  increment() {
    this.state.count++;
  }
}

style {
  .count {
    color: #09c;
    font-size: 3em;
  }
  .press-me {
    padding: 0.5em;
  }
}

<output.count>
  ${state.count}
</output>
<button.press-me on-click('increment')>
  Press me!
</button>
~~~

Source: [0517-marko-js-marko.md](markdown-export/0517-marko-js-marko.md#L68) | Repository: marko-js/marko | Repository URL: https://github.com/marko-js/marko | Markdown source: README.md | SHA: d3408f98179d270a4d423b163484eed6bfc07a45 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~marko
<output.count>
  ${state.count}
</output>
<button.press-me on-click('increment')>
  Press me!
</button>
~~~

Source: [0517-marko-js-marko.md](markdown-export/0517-marko-js-marko.md#L110) | Repository: marko-js/marko | Repository URL: https://github.com/marko-js/marko | Markdown source: README.md | SHA: d3408f98179d270a4d423b163484eed6bfc07a45 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~marko
ul.example-list
  for|color| of=[a, b, c]
    li -- ${color}
~~~

Source: [0517-marko-js-marko.md](markdown-export/0517-marko-js-marko.md#L118) | Repository: marko-js/marko | Repository URL: https://github.com/marko-js/marko | Markdown source: README.md | SHA: d3408f98179d270a4d423b163484eed6bfc07a45 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~marko
<ul class="example-list">
  <for|color| of=[a, b, c]>
    <li>${color}</li>
  </for>
</ul>
~~~

Source: [0519-nodesource-distributions.md](markdown-export/0519-nodesource-distributions.md#L299) | Repository: nodesource/distributions | Repository URL: https://github.com/nodesource/distributions | Markdown source: README.md | SHA: db201daf18f2832b6b98fae378ca863b15f98244 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~text
yum install gcc-c++ make
# or: yum groupinstall 'Development Tools'
~~~

Source: [0522-cobiwave-simplefolio.md](markdown-export/0522-cobiwave-simplefolio.md#L319) | Repository: cobiwave/simplefolio | Repository URL: https://github.com/cobiwave/simplefolio | Markdown source: README.md | SHA: 2028d8528dad0edde039e03ad88e5dade197ba55 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~scss
// Default values
$main-color: #02aab0;
$secondary-color: #00cdac;
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L86) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~viml
Plug 'nvim-lua/plenary.nvim'
Plug 'nvim-telescope/telescope.nvim', { 'tag': '0.1.5' }
" or                                , { 'branch': '0.1.x' }
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L94) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~viml
call dein#add('nvim-lua/plenary.nvim')
call dein#add('nvim-telescope/telescope.nvim', { 'rev': '0.1.5' })
" or                                         , { 'rev': '0.1.x' })
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L102) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~lua
use {
  'nvim-telescope/telescope.nvim', tag = '0.1.5',
-- or                            , branch = '0.1.x',
  requires = { {'nvim-lua/plenary.nvim'} }
}
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L112) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~lua
-- init.lua:
    {
    'nvim-telescope/telescope.nvim', tag = '0.1.5',
-- or                              , branch = '0.1.x',
      dependencies = { 'nvim-lua/plenary.nvim' }
    }

-- plugins/telescope.lua:
return {
    'nvim-telescope/telescope.nvim', tag = '0.1.5',
-- or                              , branch = '0.1.x',
      dependencies = { 'nvim-lua/plenary.nvim' }
    }
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L143) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~viml
" Find files using Telescope command-line sugar.
nnoremap <leader>ff <cmd>Telescope find_files<cr>
nnoremap <leader>fg <cmd>Telescope live_grep<cr>
nnoremap <leader>fb <cmd>Telescope buffers<cr>
nnoremap <leader>fh <cmd>Telescope help_tags<cr>

" Using Lua functions
nnoremap <leader>ff <cmd>lua require('telescope.builtin').find_files()<cr>
nnoremap <leader>fg <cmd>lua require('telescope.builtin').live_grep()<cr>
nnoremap <leader>fb <cmd>lua require('telescope.builtin').buffers()<cr>
nnoremap <leader>fh <cmd>lua require('telescope.builtin').help_tags()<cr>
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L159) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~lua
local builtin = require('telescope.builtin')
vim.keymap.set('n', '<leader>ff', builtin.find_files, {})
vim.keymap.set('n', '<leader>fg', builtin.live_grep, {})
vim.keymap.set('n', '<leader>fb', builtin.buffers, {})
vim.keymap.set('n', '<leader>fh', builtin.help_tags, {})
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L186) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~lua
require('telescope').setup{
  defaults = {
    -- Default configuration for telescope goes here:
    -- config_key = value,
    mappings = {
      i = {
        -- map actions.which_key to <C-h> (default: <C-/>)
        -- actions.which_key shows the mappings for your picker,
        -- e.g. git_{create, delete, ...}_branch for the git_branches picker
        ["<C-h>"] = "which_key"
      }
    }
  },
  pickers = {
    -- Default configuration for builtin pickers goes here:
    -- picker_name = {
    --   picker_config_key = value,
    --   ...
    -- }
    -- Now the picker_config_key will be applied every time you call this
    -- builtin picker
  },
  extensions = {
    -- Your extension configuration goes here:
    -- extension_name = {
    --   extension_config_key = value,
    -- }
    -- please take a look at the readme of the extension you want to configure
  }
}
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L227) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~lua
lua << EOF
require('telescope').setup{
  -- ...
}
EOF
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L277) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~lua
-- Built-in actions
local transform_mod = require('telescope.actions.mt').transform_mod

-- or create your custom action
local my_cool_custom_action = transform_mod({
  x = function(prompt_bufnr)
    print("This function ran after another action. Prompt_bufnr: " .. prompt_bufnr)
    -- Enter your function logic here. You can take inspiration from lua/telescope/actions.lua
  end,
})
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L299) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vim
:lua require'telescope.builtin'.planets{}

:nnoremap <Leader>pp :lua require'telescope.builtin'.planets{}
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L411) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~lua
vim.api.nvim_create_autocmd("User", {
  pattern = "TelescopePreviewerLoaded",
  callback = function(args)
    if args.data.filetype ~= "help" then
      vim.wo.number = true
    elseif args.data.bufname:match("*.csv") then
      vim.wo.wrap = false
    end
  end,
})
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L502) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vim
nnoremap <Leader>f :lua require'telescope.builtin'.find_files(require('telescope.themes').get_dropdown({}))<cr>
" Change an option
nnoremap <Leader>f :lua require'telescope.builtin'.find_files(require('telescope.themes').get_dropdown({ winblend = 10 }))<cr>
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L510) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vim
Telescope find_files theme=dropdown
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L540) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~viml
" Show all builtin pickers
:Telescope

" Tab completion
:Telescope |<tab>
:Telescope find_files

" Setting options
:Telescope find_files prompt_prefix=🔍

" If the option accepts a Lua table as its value, you can use, to connect each
" command string, e.g.: find_command, vimgrep_arguments are both options that
" accept a Lua table as a value. So, you can configure them on the command line
"like so:
:Telescope find_files find_command=rg,--ignore,--hidden,--files prompt_prefix=🔍
~~~

Source: [0527-nvim-telescope-telescope.nvim.md](markdown-export/0527-nvim-telescope-telescope.nvim.md#L603) | Repository: nvim-telescope/telescope.nvim | Repository URL: https://github.com/nvim-telescope/telescope.nvim | Markdown source: README.md | SHA: a4ec72e91582cf4ec1eb39a701dc4b2dc3d703dd | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~viml
" Run the `configurations` picker from nvim-dap
:Telescope dap configurations
~~~

Source: [0537-rui314-mold.md](markdown-export/0537-rui314-mold.md#L133) | Repository: rui314/mold | Repository URL: https://github.com/rui314/mold | Markdown source: README.md | SHA: f454f27014bc3abe9fc7afd00344e94bd687b294 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~toml
[target.x86_64-unknown-linux-gnu]
linker = "clang"
rustflags = ["-C", "link-arg=-fuse-ld=/path/to/mold"]
~~~

Source: [0537-rui314-mold.md](markdown-export/0537-rui314-mold.md#L144) | Repository: rui314/mold | Repository URL: https://github.com/rui314/mold | Markdown source: README.md | SHA: f454f27014bc3abe9fc7afd00344e94bd687b294 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~toml
[target.x86_64-unknown-linux-gnu]
rustflags = ["-C", "link-arg=-fuse-ld=/path/to/mold"]
~~~

Source: [0537-rui314-mold.md](markdown-export/0537-rui314-mold.md#L158) | Repository: rui314/mold | Repository URL: https://github.com/rui314/mold | Markdown source: README.md | SHA: f454f27014bc3abe9fc7afd00344e94bd687b294 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~nim
when findExe("mold").len > 0 and defined(linux):
  switch("passL", "-fuse-ld=mold")
~~~

Source: [0539-twbs-bootstrap-sass.md](markdown-export/0539-twbs-bootstrap-sass.md#L34) | Repository: twbs/bootstrap-sass | Repository URL: https://github.com/twbs/bootstrap-sass | Markdown source: README.md | SHA: 288f1036fde77d574bd5efb9269e23ca0d9a2a59 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~scss
// "bootstrap-sprockets" must be imported before "bootstrap" and "bootstrap/variables"
@import "bootstrap-sprockets";
@import "bootstrap";
~~~

Source: [0539-twbs-bootstrap-sass.md](markdown-export/0539-twbs-bootstrap-sass.md#L94) | Repository: twbs/bootstrap-sass | Repository URL: https://github.com/twbs/bootstrap-sass | Markdown source: README.md | SHA: 288f1036fde77d574bd5efb9269e23ca0d9a2a59 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~scss
$icon-font-path: "bootstrap-sass/assets/fonts/bootstrap/";
@import "bootstrap-sass/assets/stylesheets/bootstrap-sprockets";
@import "bootstrap-sass/assets/stylesheets/bootstrap";
~~~

Source: [0539-twbs-bootstrap-sass.md](markdown-export/0539-twbs-bootstrap-sass.md#L133) | Repository: twbs/bootstrap-sass | Repository URL: https://github.com/twbs/bootstrap-sass | Markdown source: README.md | SHA: 288f1036fde77d574bd5efb9269e23ca0d9a2a59 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~scss
// Import mincer asset paths helper integration
@import "bootstrap-mincer";
@import "bootstrap";
~~~

Source: [0539-twbs-bootstrap-sass.md](markdown-export/0539-twbs-bootstrap-sass.md#L164) | Repository: twbs/bootstrap-sass | Repository URL: https://github.com/twbs/bootstrap-sass | Markdown source: README.md | SHA: 288f1036fde77d574bd5efb9269e23ca0d9a2a59 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~scss
@import 'bootstrap-custom';
~~~

Source: [0539-twbs-bootstrap-sass.md](markdown-export/0539-twbs-bootstrap-sass.md#L226) | Repository: twbs/bootstrap-sass | Repository URL: https://github.com/twbs/bootstrap-sass | Markdown source: README.md | SHA: 288f1036fde77d574bd5efb9269e23ca0d9a2a59 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~scss
"#{$icon-font-path}#{$icon-font-name}.eot"
~~~

Source: [0539-twbs-bootstrap-sass.md](markdown-export/0539-twbs-bootstrap-sass.md#L234) | Repository: twbs/bootstrap-sass | Repository URL: https://github.com/twbs/bootstrap-sass | Markdown source: README.md | SHA: 288f1036fde77d574bd5efb9269e23ca0d9a2a59 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~scss
@import "bootstrap-compass";
@import "bootstrap";
~~~

Source: [0549-browserslist-browserslist.md](markdown-export/0549-browserslist-browserslist.md#L498) | Repository: browserslist/browserslist | Repository URL: https://github.com/browserslist/browserslist | Markdown source: README.md | SHA: e5c7912ea6596555ffc6015e3ba2b2856d47cbb8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ini
[production]
> 1%
not dead

[modern]
last 1 chrome version
last 1 firefox version

[ssr]
node 12
~~~

Source: [0552-fengyuanchen-cropperjs.md](markdown-export/0552-fengyuanchen-cropperjs.md#L42) | Repository: fengyuanchen/cropperjs | Repository URL: https://github.com/fengyuanchen/cropperjs | Markdown source: README.md | SHA: 7be8282e7cabfddf6d7d83708ad49f6df22f966d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~text
dist/
├── cropper.css
├── cropper.min.css   (compressed)
├── cropper.js        (UMD)
├── cropper.min.js    (UMD, compressed)
├── cropper.common.js (CommonJS, default)
└── cropper.esm.js    (ES Module)
~~~

Source: [0555-rubocop-rubocop.md](markdown-export/0555-rubocop-rubocop.md#L45) | Repository: rubocop/rubocop | Repository URL: https://github.com/rubocop/rubocop | Markdown source: README.md | SHA: 7b11c9ee9a5f6280d369e84ca0562badea47f257 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~rb
gem 'rubocop', require: false
~~~

Source: [0555-rubocop-rubocop.md](markdown-export/0555-rubocop-rubocop.md#L55) | Repository: rubocop/rubocop | Repository URL: https://github.com/rubocop/rubocop | Markdown source: README.md | SHA: 7b11c9ee9a5f6280d369e84ca0562badea47f257 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~rb
gem 'rubocop', '~> 1.60', require: false
~~~

Source: [0555-rubocop-rubocop.md](markdown-export/0555-rubocop-rubocop.md#L98) | Repository: rubocop/rubocop | Repository URL: https://github.com/rubocop/rubocop | Markdown source: README.md | SHA: 7b11c9ee9a5f6280d369e84ca0562badea47f257 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~markdown
[![Ruby Style Guide](https://img.shields.io/badge/code_style-rubocop-brightgreen.svg)](https://github.com/rubocop/rubocop)

[![Ruby Style Guide](https://img.shields.io/badge/code_style-community-brightgreen.svg)](https://rubystyle.guide)
~~~

Source: [0558-filamentphp-filament.md](markdown-export/0558-filamentphp-filament.md#L87) | Repository: filamentphp/filament | Repository URL: https://github.com/filamentphp/filament | Markdown source: README.md | SHA: 3bd4554c460306c371e6fe5a290c168d16805f5e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsonc
{
    // ...
    "require": {
        "filament/filament": "*",
    },
    "minimum-stability": "dev",
    "repositories": [
        {
            "type": "path",
            "url": "filament/packages/*"
        }
    ],
    // ...
}
~~~

Source: [0560-SVProgressHUD-SVProgressHUD.md](markdown-export/0560-SVProgressHUD-SVProgressHUD.md#L55) | Repository: SVProgressHUD/SVProgressHUD | Repository URL: https://github.com/SVProgressHUD/SVProgressHUD | Markdown source: README.md | SHA: 602aefebae4f9dcefa6b5e6e9650fbead36f6569 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ogdl
github "SVProgressHUD/SVProgressHUD"
~~~

Source: [0563-daimajia-AndroidSwipeLayout.md](markdown-export/0563-daimajia-AndroidSwipeLayout.md#L41) | Repository: daimajia/AndroidSwipeLayout | Repository URL: https://github.com/daimajia/AndroidSwipeLayout | Markdown source: README.md | SHA: 55c53938ba1e1b254c15d6f0155cc0e870527051 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~groovy
dependencies {
    compile 'com.android.support:recyclerview-v7:21.0.0'
    compile 'com.android.support:support-v4:20.+'
    compile "com.daimajia.swipelayout:library:1.2.0@aar"
}
~~~

Source: [0576-sinatra-sinatra.md](markdown-export/0576-sinatra-sinatra.md#L1197) | Repository: sinatra/sinatra | Repository URL: https://github.com/sinatra/sinatra | Markdown source: README.md | SHA: 5dcbd7bdcfc5728fed733b6c40df5957ed50e9be | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~text
$ ruby -e "require 'securerandom'; puts SecureRandom.hex(64)"
99ae8af...snip...ec0f262ac
~~~

Source: [0589-ecomfe-vue-echarts.md](markdown-export/0589-ecomfe-vue-echarts.md#L50) | Repository: ecomfe/vue-echarts | Repository URL: https://github.com/ecomfe/vue-echarts | Markdown source: README.md | SHA: 9b0bf9f9a31e6c500563707fef3fd8d487469794 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vue
<template>
  <v-chart class="chart" :option="option" />
</template>

<script setup>
import { use } from "echarts/core";
import { CanvasRenderer } from "echarts/renderers";
import { PieChart } from "echarts/charts";
import {
  TitleComponent,
  TooltipComponent,
  LegendComponent
} from "echarts/components";
import VChart, { THEME_KEY } from "vue-echarts";
import { ref, provide } from "vue";

use([
  CanvasRenderer,
  PieChart,
  TitleComponent,
  TooltipComponent,
  LegendComponent
]);

provide(THEME_KEY, "dark");

const option = ref({
  title: {
    text: "Traffic Sources",
    left: "center"
  },
  tooltip: {
    trigger: "item",
    formatter: "{a} <br/>{b} : {c} ({d}%)"
  },
  legend: {
    orient: "vertical",
    left: "left",
    data: ["Direct", "Email", "Ad Networks", "Video Ads", "Search Engines"]
  },
  series: [
    {
      name: "Traffic Sources",
      type: "pie",
      radius: "55%",
      center: ["50%", "60%"],
      data: [
        { value: 335, name: "Direct" },
        { value: 310, name: "Email" },
        { value: 234, name: "Ad Networks" },
        { value: 135, name: "Video Ads" },
        { value: 1548, name: "Search Engines" }
      ],
      emphasis: {
        itemStyle: {
          shadowBlur: 10,
          shadowOffsetX: 0,
          shadowColor: "rgba(0, 0, 0, 0.5)"
        }
      }
    }
  ]
});
</script>

<style scoped>
.chart {
  height: 400px;
}
</style>
~~~

Source: [0589-ecomfe-vue-echarts.md](markdown-export/0589-ecomfe-vue-echarts.md#L128) | Repository: ecomfe/vue-echarts | Repository URL: https://github.com/ecomfe/vue-echarts | Markdown source: README.md | SHA: 9b0bf9f9a31e6c500563707fef3fd8d487469794 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vue
<template>
  <v-chart class="chart" :option="option" />
</template>

<script>
import { use } from "echarts/core";
import { CanvasRenderer } from "echarts/renderers";
import { PieChart } from "echarts/charts";
import {
  TitleComponent,
  TooltipComponent,
  LegendComponent
} from "echarts/components";
import VChart, { THEME_KEY } from "vue-echarts";

use([
  CanvasRenderer,
  PieChart,
  TitleComponent,
  TooltipComponent,
  LegendComponent
]);

export default {
  name: "HelloWorld",
  components: {
    VChart
  },
  provide: {
    [THEME_KEY]: "dark"
  },
  data() {
    return {
      option: {
        title: {
          text: "Traffic Sources",
          left: "center"
        },
        tooltip: {
          trigger: "item",
          formatter: "{a} <br/>{b} : {c} ({d}%)"
        },
        legend: {
          orient: "vertical",
          left: "left",
          data: [
            "Direct",
            "Email",
            "Ad Networks",
            "Video Ads",
            "Search Engines"
          ]
        },
        series: [
          {
            name: "Traffic Sources",
            type: "pie",
            radius: "55%",
            center: ["50%", "60%"],
            data: [
              { value: 335, name: "Direct" },
              { value: 310, name: "Email" },
              { value: 234, name: "Ad Networks" },
              { value: 135, name: "Video Ads" },
              { value: 1548, name: "Search Engines" }
            ],
            emphasis: {
              itemStyle: {
                shadowBlur: 10,
                shadowOffsetX: 0,
                shadowColor: "rgba(0, 0, 0, 0.5)"
              }
            }
          }
        ]
      }
    };
  }
};
</script>

<style scoped>
.chart {
  height: 400px;
}
</style>
~~~

Source: [0589-ecomfe-vue-echarts.md](markdown-export/0589-ecomfe-vue-echarts.md#L409) | Repository: ecomfe/vue-echarts | Repository URL: https://github.com/ecomfe/vue-echarts | Markdown source: README.md | SHA: 9b0bf9f9a31e6c500563707fef3fd8d487469794 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vue
<template>
  <v-chart :option="option" @highlight="handleHighlight" />
</template>
~~~

Source: [0598-maaslalani-slides.md](markdown-export/0598-maaslalani-slides.md#L52) | Repository: maaslalani/slides | Repository URL: https://github.com/maaslalani/slides | Markdown source: README.md | SHA: ae0db9ee820dc079b96dd648d1c06a67586ba2d1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~~markdown
# Welcome to Slides
A terminal based presentation tool

---

## Everything is markdown
In fact, this entire presentation is a markdown file.

---

## Everything happens in your terminal
Create slides and present them without ever leaving your terminal.

---

## Code execution
```go
package main

import "fmt"

func main() {
  fmt.Println("Execute code directly inside the slides")
}
```

You can execute code inside your slides by pressing `<C-e>`,
the output of your command will be displayed at the end of the current slide.

---

## Pre-process slides

You can add a code block with three tildes (`~`) and write a command to run *before* displaying
the slides, the text inside the code block will be passed as `stdin` to the command
and the code block will be replaced with the `stdout` of the command.

```
~~~graph-easy --as=boxart
[ A ] - to -> [ B ]
~~~
```

The above will be pre-processed to look like:

┌───┐  to   ┌───┐
│ A │ ────> │ B │
└───┘       └───┘

For security reasons, you must pass a file that has execution permissions
for the slides to be pre-processed. You can use `chmod` to add these permissions.

```bash
chmod +x file.md
```

~~~~

Source: [0606-jsx-eslint-eslint-plugin-react.md](markdown-export/0606-jsx-eslint-eslint-plugin-react.md#L35) | Repository: jsx-eslint/eslint-plugin-react | Repository URL: https://github.com/jsx-eslint/eslint-plugin-react | Markdown source: README.md | SHA: 9c67ff12b5d285a439c5a2c7581b859a5f729186 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~json5
{
  "settings": {
    "react": {
      "createClass": "createReactClass", // Regex for Component Factory to use,
                                         // default to "createReactClass"
      "pragma": "React",  // Pragma to use, default to "React"
      "fragment": "Fragment",  // Fragment to use (may be a property of <pragma>), default to "Fragment"
      "version": "detect", // React version. "detect" automatically picks the version you have installed.
                           // You can also use `16.0`, `16.3`, etc, if you want to override the detected value.
                           // It will default to "latest" and warn if missing, and to "detect" in the future
      "flowVersion": "0.53" // Flow version
    },
    "propWrapperFunctions": [
        // The names of any function used to wrap propTypes, e.g. `forbidExtraProps`. If this isn't set, any propTypes wrapped in a function will be skipped.
        "forbidExtraProps",
        {"property": "freeze", "object": "Object"},
        {"property": "myFavoriteWrapper"},
        // for rules that check exact prop wrappers
        {"property": "forbidExtraProps", "exact": true}
    ],
    "componentWrapperFunctions": [
        // The name of any function used to wrap components, e.g. Mobx `observer` function. If this isn't set, components wrapped by these functions will be skipped.
        "observer", // `property`
        {"property": "styled"}, // `object` is optional
        {"property": "observer", "object": "Mobx"},
        {"property": "observer", "object": "<pragma>"} // sets `object` to whatever value `settings.react.pragma` is set to
    ],
    "formComponents": [
      // Components used as alternatives to <form> for forms, eg. <Form endpoint={ url } />
      "CustomForm",
      {"name": "SimpleForm", "formAttribute": "endpoint"},
      {"name": "Form", "formAttribute": ["registerEndpoint", "loginEndpoint"]}, // allows specifying multiple properties if necessary
    ],
    "linkComponents": [
      // Components used as alternatives to <a> for linking, eg. <Link to={ url } />
      "Hyperlink",
      {"name": "MyLink", "linkAttribute": "to"},
      {"name": "Link", "linkAttribute": ["to", "href"]}, // allows specifying multiple properties if necessary
    ]
  }
}
~~~

Source: [0609-doccano-doccano.md](markdown-export/0609-doccano-doccano.md#L126) | Repository: doccano/doccano | Repository URL: https://github.com/doccano/doccano | Markdown source: README.md | SHA: 30058019cf21add8be024f02a9b6950dc592edce | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~plain
# platform settings
ADMIN_USERNAME=admin
ADMIN_PASSWORD=password
ADMIN_EMAIL=admin@example.com

# rabbit mq settings
RABBITMQ_DEFAULT_USER=doccano
RABBITMQ_DEFAULT_PASS=doccano

# database settings
POSTGRES_USER=doccano
POSTGRES_PASSWORD=doccano
POSTGRES_DB=doccano
~~~

Source: [0609-doccano-doccano.md](markdown-export/0609-doccano-doccano.md#L175) | Repository: doccano/doccano | Repository URL: https://github.com/doccano/doccano | Markdown source: README.md | SHA: 30058019cf21add8be024f02a9b6950dc592edce | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~tex
@misc{doccano,
  title={{doccano}: Text Annotation Tool for Human},
  url={https://github.com/doccano/doccano},
  note={Software available from https://github.com/doccano/doccano},
  author={
    Hiroki Nakayama and
    Takahiro Kubo and
    Junya Kamura and
    Yasufumi Taniguchi and
    Xu Liang},
  year={2018},
}
~~~

Source: [0619-flame-engine-flame.md](markdown-export/0619-flame-engine-flame.md#L149) | Repository: flame-engine/flame | Repository URL: https://github.com/flame-engine/flame | Markdown source: README.md | SHA: 6abbfbd9a244dfaaa3c90ba5392882a4d9185442 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~txt
[![Powered by Flame](https://img.shields.io/badge/Powered%20by-%F0%9F%94%A5-orange.svg)](https://flame-engine.org)
[![Powered by Flame](https://img.shields.io/badge/Powered%20by-%F0%9F%94%A5-orange.svg?style=flat-square)](https://flame-engine.org)
[![Powered by Flame](https://img.shields.io/badge/Powered%20by-%F0%9F%94%A5-orange.svg?style=for-the-badge)](https://flame-engine.org)
~~~

Source: [0636-JetBrains-ideavim.md](markdown-export/0636-JetBrains-ideavim.md#L126) | Repository: JetBrains/ideavim | Repository URL: https://github.com/JetBrains/ideavim | Markdown source: README.md | SHA: 214013c9a89caf407d8b92dc47edb5f080ce8e20 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vim
""" Map leader to space ---------------------
let mapleader=" "

""" Plugins  --------------------------------
set surround
set multiple-cursors
set commentary
set argtextobj
set easymotion
set textobj-entire
set ReplaceWithRegister

""" Plugin settings -------------------------
let g:argtextobj_pairs="[:],(:),<:>"

""" Common settings -------------------------
set showmode
set so=5
set incsearch
set nu

""" Idea specific settings ------------------
set ideajoin
set ideastatusicon=gray
set idearefactormode=keep

""" Mappings --------------------------------
map <leader>f <Plug>(easymotion-s)
map <leader>e <Plug>(easymotion-f)

map <leader>d <Action>(Debug)
map <leader>r <Action>(RenameElement)
map <leader>c <Action>(Stop)
map <leader>z <Action>(ToggleDistractionFreeMode)

map <leader>s <Action>(SelectInProjectView)
map <leader>a <Action>(Annotate)
map <leader>h <Action>(Vcs.ShowTabbedFileHistory)
map <S-Space> <Action>(GotoNextError)

map <leader>b <Action>(ToggleLineBreakpoint)
map <leader>o <Action>(FileStructurePopup)
~~~

Source: [0636-JetBrains-ideavim.md](markdown-export/0636-JetBrains-ideavim.md#L177) | Repository: JetBrains/ideavim | Repository URL: https://github.com/JetBrains/ideavim | Markdown source: README.md | SHA: 214013c9a89caf407d8b92dc47edb5f080ce8e20 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vim
" Show a few lines of context around the cursor. Note that this makes the
" text scroll if you mouse-click near the start or end of the window.
set scrolloff=5

" Do incremental searching.
set incsearch

" Don't use Ex mode, use Q for formatting.
map Q gq
~~~

Source: [0636-JetBrains-ideavim.md](markdown-export/0636-JetBrains-ideavim.md#L244) | Repository: JetBrains/ideavim | Repository URL: https://github.com/JetBrains/ideavim | Markdown source: README.md | SHA: 214013c9a89caf407d8b92dc47edb5f080ce8e20 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vim
" Map \r to the Reformat Code action
:map \r <Action>(ReformatCode)

" Map <leader>d to start debug
:map <leader>d <Action>(Debug)

" Map \b to toggle the breakpoint on the current line
:map \b <Action>(ToggleLineBreakpoint)
~~~

Source: [0640-adrai-flowchart.js.md](markdown-export/0640-adrai-flowchart.js.md#L12) | Repository: adrai/flowchart.js | Repository URL: https://github.com/adrai/flowchart.js | Markdown source: README.md | SHA: 03849acf0611ad1ba5649962cec146a026665392 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~flowchart
st=>start: Start:>http://www.google.com[blank]
e=>end:>http://www.google.com
getInfo=>input: Input Info
op1=>operation: My Operation
sub1=>subroutine: My Subroutine
cond=>condition: Yes
or No?:>http://www.google.com
io=>inputoutput: catch something...
printInfo=>output: Print info
para=>parallel: parallel tasks

st->getInfo->op1->cond
cond(yes)->io->printInfo->e
cond(no)->para
para(path1, bottom)->sub1(right)->op1
para(path2, top)->op1
~~~

Source: [0640-adrai-flowchart.js.md](markdown-export/0640-adrai-flowchart.js.md#L68) | Repository: adrai/flowchart.js | Repository URL: https://github.com/adrai/flowchart.js | Markdown source: README.md | SHA: 03849acf0611ad1ba5649962cec146a026665392 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~flowchart
st=>start: start
~~~

Source: [0640-adrai-flowchart.js.md](markdown-export/0640-adrai-flowchart.js.md#L78) | Repository: adrai/flowchart.js | Repository URL: https://github.com/adrai/flowchart.js | Markdown source: README.md | SHA: 03849acf0611ad1ba5649962cec146a026665392 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~flowchart
e=>end: end
~~~

Source: [0640-adrai-flowchart.js.md](markdown-export/0640-adrai-flowchart.js.md#L87) | Repository: adrai/flowchart.js | Repository URL: https://github.com/adrai/flowchart.js | Markdown source: README.md | SHA: 03849acf0611ad1ba5649962cec146a026665392 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~flowchart
op1=>operation: operation
~~~

Source: [0640-adrai-flowchart.js.md](markdown-export/0640-adrai-flowchart.js.md#L96) | Repository: adrai/flowchart.js | Repository URL: https://github.com/adrai/flowchart.js | Markdown source: README.md | SHA: 03849acf0611ad1ba5649962cec146a026665392 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~flowchart
io=>inputoutput: inputoutput
~~~

Source: [0640-adrai-flowchart.js.md](markdown-export/0640-adrai-flowchart.js.md#L105) | Repository: adrai/flowchart.js | Repository URL: https://github.com/adrai/flowchart.js | Markdown source: README.md | SHA: 03849acf0611ad1ba5649962cec146a026665392 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~flowchart
getInfo=>input: Input info
~~~

Source: [0640-adrai-flowchart.js.md](markdown-export/0640-adrai-flowchart.js.md#L114) | Repository: adrai/flowchart.js | Repository URL: https://github.com/adrai/flowchart.js | Markdown source: README.md | SHA: 03849acf0611ad1ba5649962cec146a026665392 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~flowchart
printInfo=>output: Print info
~~~

Source: [0640-adrai-flowchart.js.md](markdown-export/0640-adrai-flowchart.js.md#L123) | Repository: adrai/flowchart.js | Repository URL: https://github.com/adrai/flowchart.js | Markdown source: README.md | SHA: 03849acf0611ad1ba5649962cec146a026665392 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~flowchart
sub1=>subroutine: subroutine
~~~

Source: [0640-adrai-flowchart.js.md](markdown-export/0640-adrai-flowchart.js.md#L132) | Repository: adrai/flowchart.js | Repository URL: https://github.com/adrai/flowchart.js | Markdown source: README.md | SHA: 03849acf0611ad1ba5649962cec146a026665392 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~flowchart
cond=>condition: condition
Yes or No?
~~~

Source: [0640-adrai-flowchart.js.md](markdown-export/0640-adrai-flowchart.js.md#L142) | Repository: adrai/flowchart.js | Repository URL: https://github.com/adrai/flowchart.js | Markdown source: README.md | SHA: 03849acf0611ad1ba5649962cec146a026665392 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~flowchart
para=>parallel: parallel
~~~

Source: [0649-wojtekmaj-react-pdf.md](markdown-export/0649-wojtekmaj-react-pdf.md#L80) | Repository: wojtekmaj/react-pdf | Repository URL: https://github.com/wojtekmaj/react-pdf | Markdown source: README.md | SHA: 3676e7dca9aec7a3aa70bd367f36eaddf49dbb04 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~diff
module.exports = {
+ webpack: (config) => {
+   config.resolve.alias.canvas = false;

+   return config;
+ },
}
~~~

Source: [0656-heartcombo-simple_form.md](markdown-export/0656-heartcombo-simple_form.md#L128) | Repository: heartcombo/simple_form | Repository URL: https://github.com/heartcombo/simple_form | Markdown source: README.md | SHA: 44e34a76ae068d001182617b0665cca7be70f34b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~erb
<%= simple_form_for @user do |f| %>
  <%= f.input :username %>
  <%= f.input :password %>
  <%= f.button :submit %>
<% end %>
~~~

Source: [0656-heartcombo-simple_form.md](markdown-export/0656-heartcombo-simple_form.md#L142) | Repository: heartcombo/simple_form | Repository URL: https://github.com/heartcombo/simple_form | Markdown source: README.md | SHA: 44e34a76ae068d001182617b0665cca7be70f34b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~erb
<%= simple_form_for @user do |f| %>
  <%= f.input :username, label: 'Your username please', error: 'Username is mandatory, please specify one' %>
  <%= f.input :password, hint: 'No special characters.' %>
  <%= f.input :email, placeholder: 'user@domain.com' %>
  <%= f.input :remember_me, inline_label: 'Yes, remember me' %>
  <%= f.button :submit %>
<% end %>
~~~

Source: [0656-heartcombo-simple_form.md](markdown-export/0656-heartcombo-simple_form.md#L155) | Repository: heartcombo/simple_form | Repository URL: https://github.com/heartcombo/simple_form | Markdown source: README.md | SHA: 44e34a76ae068d001182617b0665cca7be70f34b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~erb
<%= simple_form_for @user do |f| %>
  <%= f.input :username, label_html: { class: 'my_class' }, hint_html: { class: 'hint_class' } %>
  <%= f.input :password, hint: false, error_html: { id: 'password_error' } %>
  <%= f.input :password_confirmation, label: false %>
  <%= f.button :submit %>
<% end %>
~~~

Source: [0656-heartcombo-simple_form.md](markdown-export/0656-heartcombo-simple_form.md#L167) | Repository: heartcombo/simple_form | Repository URL: https://github.com/heartcombo/simple_form | Markdown source: README.md | SHA: 44e34a76ae068d001182617b0665cca7be70f34b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~erb
<%= simple_form_for @user do |f| %>
  <%= f.input :username, input_html: { class: 'special' } %>
  <%= f.input :password, input_html: { maxlength: 20 } %>
  <%= f.input :remember_me, input_html: { value: '1' } %>
  <%= f.button :submit %>
<% end %>
~~~

Source: [0656-heartcombo-simple_form.md](markdown-export/0656-heartcombo-simple_form.md#L180) | Repository: heartcombo/simple_form | Repository URL: https://github.com/heartcombo/simple_form | Markdown source: README.md | SHA: 44e34a76ae068d001182617b0665cca7be70f34b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~erb
<%= simple_form_for @user, defaults: { input_html: { class: 'default_class' } } do |f| %>
  <%= f.input :username, input_html: { class: 'special' } %>
  <%= f.input :password, input_html: { maxlength: 20 } %>
  <%= f.input :remember_me, input_html: { value: '1' } %>
  <%= f.button :submit %>
<% end %>
~~~

Source: [0656-heartcombo-simple_form.md](markdown-export/0656-heartcombo-simple_form.md#L192) | Repository: heartcombo/simple_form | Repository URL: https://github.com/heartcombo/simple_form | Markdown source: README.md | SHA: 44e34a76ae068d001182617b0665cca7be70f34b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~erb
<%= simple_form_for @user do |f| %>
  <%= f.input :username, wrapper_html: { class: 'username' } %>
  <%= f.input :password, wrapper_html: { id: 'password' } %>
  <%= f.input :remember_me, wrapper_html: { class: 'options' } %>
  <%= f.button :submit %>
<% end %>
~~~

Source: [0656-heartcombo-simple_form.md](markdown-export/0656-heartcombo-simple_form.md#L210) | Repository: heartcombo/simple_form | Repository URL: https://github.com/heartcombo/simple_form | Markdown source: README.md | SHA: 44e34a76ae068d001182617b0665cca7be70f34b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~erb
<%= simple_form_for @user do |f| %>
  <%= f.input :name, required: false %>
  <%= f.input :username %>
  <%= f.input :password %>
  <%= f.button :submit %>
<% end %>
~~~

Source: [0656-heartcombo-simple_form.md](markdown-export/0656-heartcombo-simple_form.md#L228) | Repository: heartcombo/simple_form | Repository URL: https://github.com/heartcombo/simple_form | Markdown source: README.md | SHA: 44e34a76ae068d001182617b0665cca7be70f34b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~erb
<%= simple_form_for @user do |f| %>
  <%= f.input :username %>
  <%= f.input :password %>
  <%= f.input :description, as: :text %>
  <%= f.input :accepts,     as: :radio_buttons %>
  <%= f.button :submit %>
<% end %>
~~~

Source: [0656-heartcombo-simple_form.md](markdown-export/0656-heartcombo-simple_form.md#L246) | Repository: heartcombo/simple_form | Repository URL: https://github.com/heartcombo/simple_form | Markdown source: README.md | SHA: 44e34a76ae068d001182617b0665cca7be70f34b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~erb
<%= simple_form_for @user do |f| %>
  <%= f.input :username, disabled: true, hint: 'You cannot change your username.' %>
  <%= f.button :submit %>
<% end %>
~~~

Source: [0656-heartcombo-simple_form.md](markdown-export/0656-heartcombo-simple_form.md#L255) | Repository: heartcombo/simple_form | Repository URL: https://github.com/heartcombo/simple_form | Markdown source: README.md | SHA: 44e34a76ae068d001182617b0665cca7be70f34b | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~erb
<%= simple_form_for @user do |f| %>
  <%= f.input :date_of_birth, as: :date, start_year: Date.today.year - 90,
                              end_year: Date.today.year - 12, discard_day: true,
                              order: [:month, :year] %>
  <%= f.input :accepts, as: :boolean, checked_value: 'positive', unchecked_value: 'negative' %>
  <%= f.button :submit %>
<% end %>
~~~

Source: [0663-quickemu-project-quickemu.md](markdown-export/0663-quickemu-project-quickemu.md#L422) | Repository: quickemu-project/quickemu | Repository URL: https://github.com/quickemu-project/quickemu | Markdown source: README.md | SHA: 7c5bd7bd7bf2b559435806c48c6337ecbb05ea3d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~plain
IMPORTANT NOTICE: This tool force-enables TRIM for all relevant attached devices, even though such devices may not have been validated for data integrity while using TRIM. Use of this tool to enable TRIM may result in unintended data loss or data corruption. It should not be used in a commercial operating environment or with important data. Before using this tool, you should back up all of your data and regularly back up data while TRIM is enabled. This tool is provided on an "as is" basis. APPLE MAKES NO WARRANTIES, EXPRESS OR IMPLIED, INCLUDING WITHOUT LIMITATION THE IMPLIED WARRANTIES OF NON-INFRINGEMENT, MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE, REGARDING THIS TOOL OR ITS USE ALONE OR IN COMBINATION WITH YOUR DEVICES, SYSTEMS, OR SERVICES. BY USING THIS TOOL TO ENABLE TRIM, YOU AGREE THAT, TO THE EXTENT PERMITTED BY APPLICABLE LAW, USE OF THE TOOL IS AT YOUR SOLE RISK AND THAT THE ENTIRE RISK AS TO SATISFACTORY QUALITY, PERFORMANCE, ACCURACY AND EFFORT IS WITH YOU.
Are you sure you with to proceed (y/N)?
~~~

Source: [0663-quickemu-project-quickemu.md](markdown-export/0663-quickemu-project-quickemu.md#L429) | Repository: quickemu-project/quickemu | Repository URL: https://github.com/quickemu-project/quickemu | Markdown source: README.md | SHA: 7c5bd7bd7bf2b559435806c48c6337ecbb05ea3d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~plain
Your system will immediately reboot when this is complete.
Is this OK (y/N)?
~~~

Source: [0666-microsoft-LoRA.md](markdown-export/0666-microsoft-LoRA.md#L167) | Repository: microsoft/LoRA | Repository URL: https://github.com/microsoft/LoRA | Markdown source: README.md | SHA: 7d5deb77a1d2c04f5f244fab55905bff22aef15a | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~BibTeX
@inproceedings{
hu2022lora,
title={Lo{RA}: Low-Rank Adaptation of Large Language Models},
author={Edward J Hu and Yelong Shen and Phillip Wallis and Zeyuan Allen-Zhu and Yuanzhi Li and Shean Wang and Lu Wang and Weizhu Chen},
booktitle={International Conference on Learning Representations},
year={2022},
url={https://openreview.net/forum?id=nZeVKeeFYf9}
}
~~~

Source: [0680-MichalLytek-type-graphql.md](markdown-export/0680-MichalLytek-type-graphql.md#L48) | Repository: MichalLytek/type-graphql | Repository URL: https://github.com/MichalLytek/type-graphql | Markdown source: README.md | SHA: 908e06e7c4bf9f644f3ea18cdc55375f82e290a9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~graphql
type Recipe {
  id: ID!
  title: String!
  ratings: [Rate!]!
  averageRating: Float
}
~~~

Source: [0680-MichalLytek-type-graphql.md](markdown-export/0680-MichalLytek-type-graphql.md#L85) | Repository: MichalLytek/type-graphql | Repository URL: https://github.com/MichalLytek/type-graphql | Markdown source: README.md | SHA: 908e06e7c4bf9f644f3ea18cdc55375f82e290a9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~graphql
type Query {
  recipes: [Recipe!]!
}

type Mutation {
  removeRecipe(id: String!): Boolean!
}
~~~

Source: [0706-xmartlabs-XLPagerTabStrip.md](markdown-export/0706-xmartlabs-XLPagerTabStrip.md#L319) | Repository: xmartlabs/XLPagerTabStrip | Repository URL: https://github.com/xmartlabs/XLPagerTabStrip | Markdown source: README.md | SHA: 280fdf507bad20330159d889a8f48506ec24fda8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ogdl
github "xmartlabs/XLPagerTabStrip" ~> 9.0
~~~

Source: [0712-Cysharp-UniTask.md](markdown-export/0712-Cysharp-UniTask.md#L56) | Repository: Cysharp/UniTask | Repository URL: https://github.com/Cysharp/UniTask | Markdown source: README.md | SHA: c6eb446950c8c98a4dc2a8b551951b8b760635e9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~csharp
// extension awaiter/methods can be used by this namespace
using Cysharp.Threading.Tasks;

// You can return type as struct UniTask<T>(or UniTask), it is unity specialized lightweight alternative of Task<T>
// zero allocation and fast excution for zero overhead async/await integrate with Unity
async UniTask<string> DemoAsync()
{
    // You can await Unity's AsyncObject
    var asset = await Resources.LoadAsync<TextAsset>("foo");
    var txt = (await UnityWebRequest.Get("https://...").SendWebRequest()).downloadHandler.text;
    await SceneManager.LoadSceneAsync("scene2");

    // .WithCancellation enables Cancel, GetCancellationTokenOnDestroy synchornizes with lifetime of GameObject
    var asset2 = await Resources.LoadAsync<TextAsset>("bar").WithCancellation(this.GetCancellationTokenOnDestroy());

    // .ToUniTask accepts progress callback(and all options), Progress.Create is a lightweight alternative of IProgress<T>
    var asset3 = await Resources.LoadAsync<TextAsset>("baz").ToUniTask(Progress.Create<float>(x => Debug.Log(x)));

    // await frame-based operation like a coroutine
    await UniTask.DelayFrame(100); 

    // replacement of yield return new WaitForSeconds/WaitForSecondsRealtime
    await UniTask.Delay(TimeSpan.FromSeconds(10), ignoreTimeScale: false);
    
    // yield any playerloop timing(PreUpdate, Update, LateUpdate, etc...)
    await UniTask.Yield(PlayerLoopTiming.PreLateUpdate);

    // replacement of yield return null
    await UniTask.Yield();
    await UniTask.NextFrame();

    // replacement of WaitForEndOfFrame
#if UNITY_2023_1_OR_NEWER
    await UniTask.WaitForEndOfFrame();
#else
    // requires MonoBehaviour(CoroutineRunner))
    await UniTask.WaitForEndOfFrame(this); // this is MonoBehaviour
#endif

    // replacement of yield return new WaitForFixedUpdate(same as UniTask.Yield(PlayerLoopTiming.FixedUpdate))
    await UniTask.WaitForFixedUpdate();
    
    // replacement of yield return WaitUntil
    await UniTask.WaitUntil(() => isActive == false);

    // special helper of WaitUntil
    await UniTask.WaitUntilValueChanged(this, x => x.isActive);

    // You can await IEnumerator coroutines
    await FooCoroutineEnumerator();

    // You can await a standard task
    await Task.Run(() => 100);

    // Multithreading, run on ThreadPool under this code
    await UniTask.SwitchToThreadPool();

    /* work on ThreadPool */

    // return to MainThread(same as `ObserveOnMainThread` in UniRx)
    await UniTask.SwitchToMainThread();

    // get async webrequest
    async UniTask<string> GetTextAsync(UnityWebRequest req)
    {
        var op = await req.SendWebRequest();
        return op.downloadHandler.text;
    }

    var task1 = GetTextAsync(UnityWebRequest.Get("http://google.com"));
    var task2 = GetTextAsync(UnityWebRequest.Get("http://bing.com"));
    var task3 = GetTextAsync(UnityWebRequest.Get("http://yahoo.com"));

    // concurrent async-wait and get results easily by tuple syntax
    var (google, bing, yahoo) = await UniTask.WhenAll(task1, task2, task3);

    // shorthand of WhenAll, tuple can await directly
    var (google2, bing2, yahoo2) = await (task1, task2, task3);

    // return async-value.(or you can use `UniTask`(no result), `UniTaskVoid`(fire and forget)).
    return (asset as TextAsset)?.text ?? throw new InvalidOperationException("Asset not found");
}
~~~

Source: [0712-Cysharp-UniTask.md](markdown-export/0712-Cysharp-UniTask.md#L151) | Repository: Cysharp/UniTask | Repository URL: https://github.com/Cysharp/UniTask | Markdown source: README.md | SHA: c6eb446950c8c98a4dc2a8b551951b8b760635e9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~csharp
* await asyncOperation;
* .WithCancellation(CancellationToken);
* .ToUniTask(IProgress, PlayerLoopTiming, CancellationToken);
~~~

Source: [0712-Cysharp-UniTask.md](markdown-export/0712-Cysharp-UniTask.md#L165) | Repository: Cysharp/UniTask | Repository URL: https://github.com/Cysharp/UniTask | Markdown source: README.md | SHA: c6eb446950c8c98a4dc2a8b551951b8b760635e9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~csharp
public async UniTaskVoid LoadManyAsync()
{
    // parallel load.
    var (a, b, c) = await UniTask.WhenAll(
        LoadAsSprite("foo"),
        LoadAsSprite("bar"),
        LoadAsSprite("baz"));
}

async UniTask<Sprite> LoadAsSprite(string path)
{
    var resource = await Resources.LoadAsync<Sprite>(path);
    return (resource as Sprite);
}
~~~

Source: [0712-Cysharp-UniTask.md](markdown-export/0712-Cysharp-UniTask.md#L184) | Repository: Cysharp/UniTask | Repository URL: https://github.com/Cysharp/UniTask | Markdown source: README.md | SHA: c6eb446950c8c98a4dc2a8b551951b8b760635e9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~csharp
public UniTask<int> WrapByUniTaskCompletionSource()
{
    var utcs = new UniTaskCompletionSource<int>();

    // when complete, call utcs.TrySetResult();
    // when failed, call utcs.TrySetException();
    // when cancel, call utcs.TrySetCanceled();

    return utcs.Task; //return UniTask<int>
}
~~~

Source: [0712-Cysharp-UniTask.md](markdown-export/0712-Cysharp-UniTask.md#L212) | Repository: Cysharp/UniTask | Repository URL: https://github.com/Cysharp/UniTask | Markdown source: README.md | SHA: c6eb446950c8c98a4dc2a8b551951b8b760635e9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~csharp
var task = UniTask.DelayFrame(10);
await task;
await task; // NG, throws Exception
~~~

Source: [0712-Cysharp-UniTask.md](markdown-export/0712-Cysharp-UniTask.md#L228) | Repository: Cysharp/UniTask | Repository URL: https://github.com/Cysharp/UniTask | Markdown source: README.md | SHA: c6eb446950c8c98a4dc2a8b551951b8b760635e9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~csharp
var cts = new CancellationTokenSource();

cancelButton.onClick.AddListener(() =>
{
    cts.Cancel();
});

await UnityWebRequest.Get("http://google.co.jp").SendWebRequest().WithCancellation(cts.Token);

await UniTask.DelayFrame(1000, cancellationToken: cts.Token);
~~~

Source: [0712-Cysharp-UniTask.md](markdown-export/0712-Cysharp-UniTask.md#L243) | Repository: Cysharp/UniTask | Repository URL: https://github.com/Cysharp/UniTask | Markdown source: README.md | SHA: c6eb446950c8c98a4dc2a8b551951b8b760635e9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~csharp
// this CancellationToken lifecycle is same as GameObject.
await UniTask.DelayFrame(1000, cancellationToken: this.GetCancellationTokenOnDestroy());
~~~

Source: [0712-Cysharp-UniTask.md](markdown-export/0712-Cysharp-UniTask.md#L250) | Repository: Cysharp/UniTask | Repository URL: https://github.com/Cysharp/UniTask | Markdown source: README.md | SHA: c6eb446950c8c98a4dc2a8b551951b8b760635e9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~csharp
await FooAsync(this.GetCancellationTokenOnDestroy());

// ---

async UniTask FooAsync(CancellationToken cancellationToken)
{
    await BarAsync(cancellationToken);
}

async UniTask BarAsync(CancellationToken cancellationToken)
{
    await UniTask.Delay(TimeSpan.FromSeconds(3), cancellationToken);
}
~~~

Source: [0712-Cysharp-UniTask.md](markdown-export/0712-Cysharp-UniTask.md#L268) | Repository: Cysharp/UniTask | Repository URL: https://github.com/Cysharp/UniTask | Markdown source: README.md | SHA: c6eb446950c8c98a4dc2a8b551951b8b760635e9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~csharp
public class MyBehaviour : MonoBehaviour
{
    CancellationTokenSource disableCancellation = new CancellationTokenSource();
    CancellationTokenSource destroyCancellation = new CancellationTokenSource();

    private void OnEnable()
    {
        if (disableCancellation != null)
        {
            disableCancellation.Dispose();
        }
        disableCancellation = new CancellationTokenSource();
    }

    private void OnDisable()
    {
        disableCancellation.Cancel();
    }

    private void OnDestroy()
    {
        destroyCancellation.Cancel();
        destroyCancellation.Dispose();
    }
}
~~~

Source: [0712-Cysharp-UniTask.md](markdown-export/0712-Cysharp-UniTask.md#L302) | Repository: Cysharp/UniTask | Repository URL: https://github.com/Cysharp/UniTask | Markdown source: README.md | SHA: c6eb446950c8c98a4dc2a8b551951b8b760635e9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~csharp
public async UniTask<int> FooAsync()
{
    await UniTask.Yield();
    throw new OperationCanceledException();
}
~~~

Source: [0712-Cysharp-UniTask.md](markdown-export/0712-Cysharp-UniTask.md#L580) | Repository: Cysharp/UniTask | Repository URL: https://github.com/Cysharp/UniTask | Markdown source: README.md | SHA: c6eb446950c8c98a4dc2a8b551951b8b760635e9 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~txt
F:Cysharp.Threading.Tasks.PlayerLoopTiming.Initialization; Isn't injected this PlayerLoop in this project.
F:Cysharp.Threading.Tasks.PlayerLoopTiming.LastInitialization; Isn't injected this PlayerLoop in this project.
F:Cysharp.Threading.Tasks.PlayerLoopTiming.EarlyUpdate; Isn't injected this PlayerLoop in this project.
F:Cysharp.Threading.Tasks.PlayerLoopTiming.LastEarlyUpdate; Isn't injected this PlayerLoop in this project.d
F:Cysharp.Threading.Tasks.PlayerLoopTiming.LastFixedUpdate; Isn't injected this PlayerLoop in this project.
F:Cysharp.Threading.Tasks.PlayerLoopTiming.PreUpdate; Isn't injected this PlayerLoop in this project.
F:Cysharp.Threading.Tasks.PlayerLoopTiming.LastPreUpdate; Isn't injected this PlayerLoop in this project.
F:Cysharp.Threading.Tasks.PlayerLoopTiming.LastUpdate; Isn't injected this PlayerLoop in this project.
F:Cysharp.Threading.Tasks.PlayerLoopTiming.PreLateUpdate; Isn't injected this PlayerLoop in this project.
F:Cysharp.Threading.Tasks.PlayerLoopTiming.LastPreLateUpdate; Isn't injected this PlayerLoop in this project.
F:Cysharp.Threading.Tasks.PlayerLoopTiming.PostLateUpdate; Isn't injected this PlayerLoop in this project.
F:Cysharp.Threading.Tasks.PlayerLoopTiming.TimeUpdate; Isn't injected this PlayerLoop in this project.
F:Cysharp.Threading.Tasks.PlayerLoopTiming.LastTimeUpdate; Isn't injected this PlayerLoop in this project.
~~~

Source: [0714-BetterErrors-better_errors.md](markdown-export/0714-BetterErrors-better_errors.md#L139) | Repository: BetterErrors/better_errors | Repository URL: https://github.com/BetterErrors/better_errors | Markdown source: README.md | SHA: d34cdb416959240faed1f672d0a0c6635aedb734 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~rb
bundle exec rspec
~~~

Source: [0714-BetterErrors-better_errors.md](markdown-export/0714-BetterErrors-better_errors.md#L145) | Repository: BetterErrors/better_errors | Repository URL: https://github.com/BetterErrors/better_errors | Markdown source: README.md | SHA: d34cdb416959240faed1f672d0a0c6635aedb734 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~rb
bundle exec rake test:all
~~~

Source: [0714-BetterErrors-better_errors.md](markdown-export/0714-BetterErrors-better_errors.md#L151) | Repository: BetterErrors/better_errors | Repository URL: https://github.com/BetterErrors/better_errors | Markdown source: README.md | SHA: d34cdb416959240faed1f672d0a0c6635aedb734 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~rb
BUNDLE_GEMFILE=gemfiles/pry09.gemfile bundle exec rspec
~~~

Source: [0720-HigherOrderCO-HVM.md](markdown-export/0720-HigherOrderCO-HVM.md#L60) | Repository: HigherOrderCO/HVM | Repository URL: https://github.com/HigherOrderCO/HVM | Markdown source: README.md | SHA: e1158217b69ec145569b893ab0cfb30ae750c8f1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~haskell
sort' :: List -> List
sort' Nil         = Nil
sort' (Cons x xs) = insert x (sort' xs)

insert :: Word64 -> List -> List
insert v Nil         = Cons v Nil
insert v (Cons x xs) = swapGT (if v > x then 1 else 0) v x xs

swapGT :: Word64 -> Word64 -> Word64 -> List -> List
swapGT 0 v x xs = Cons v (Cons x xs)
swapGT 1 v x xs = Cons x (insert v xs)
~~~

Source: [0720-HigherOrderCO-HVM.md](markdown-export/0720-HigherOrderCO-HVM.md#L130) | Repository: HigherOrderCO/HVM | Repository URL: https://github.com/HigherOrderCO/HVM | Markdown source: README.md | SHA: e1158217b69ec145569b893ab0cfb30ae750c8f1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~haskell
sort :: Arr -> Arr
sort t = toArr 0 (toMap t)

toMap :: Arr -> Map
toMap Null       = Free
toMap (Leaf a)   = radix a
toMap (Node a b) =
  merge (toMap a) (toMap b)

toArr :: Word64 -> Map -> Arr
toArr x Free       = Null
toArr x Used       = Leaf x
toArr x (Both a b) =
  let a' = toArr (x * 2 + 0) a
      b' = toArr (x * 2 + 1) b
  in Node a' b'

merge :: Map -> Map -> Map
merge Free       Free       = Free
merge Free       Used       = Used
merge Used       Free       = Used
merge Used       Used       = Used
merge Free       (Both c d) = (Both c d)
merge (Both a b) Free       = (Both a b)
merge (Both a b) (Both c d) =
  (Both (merge a c) (merge b d))
~~~

Source: [0720-HigherOrderCO-HVM.md](markdown-export/0720-HigherOrderCO-HVM.md#L212) | Repository: HigherOrderCO/HVM | Repository URL: https://github.com/HigherOrderCO/HVM | Markdown source: README.md | SHA: e1158217b69ec145569b893ab0cfb30ae750c8f1 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~haskell
-- Increments a Bits by 1
inc :: Bits -> Bits
inc xs = Bits $ \ex -> \ox -> \ix ->
  let e = ex
      o = ix
      i = \p -> ox (inc p)
  in get xs e o i

-- Adds two Bits
add :: Bits -> Bits -> Bits
add xs ys = app xs (\x -> inc x) ys

-- Muls two Bits
mul :: Bits -> Bits -> Bits
mul xs ys =
  let e = end
      o = \p -> b0 (mul p ys)
      i = \p -> add ys (b0 (mul p ys))
  in get xs e o i
~~~

Source: [0727-hugapi-hug.md](markdown-export/0727-hugapi-hug.md#L58) | Repository: hugapi/hug | Repository URL: https://github.com/hugapi/hug | Markdown source: README.md | SHA: 408249a7da5c80cc39924f8e2ef67e254bd58941 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~py
# filename: happy_birthday.py
"""A basic (single function) API written using hug"""
import hug


@hug.get('/happy_birthday')
def happy_birthday(name, age:hug.types.number=1):
    """Says happy birthday to a user"""
    return "Happy {age} Birthday {name}!".format(**locals())
~~~

Source: [0727-hugapi-hug.md](markdown-export/0727-hugapi-hug.md#L84) | Repository: hugapi/hug | Repository URL: https://github.com/hugapi/hug | Markdown source: README.md | SHA: 408249a7da5c80cc39924f8e2ef67e254bd58941 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~py
@hug.get('/greet/{event}')
def greet(event: str):
    """Greets appropriately (from http://blog.ketchum.com/how-to-write-10-common-holiday-greetings/)  """
    greetings = "Happy"
    if event == "Christmas":
        greetings = "Merry"
    if event == "Kwanzaa":
        greetings = "Joyous"
    if event == "wishes":
        greetings = "Warm"

    return "{greetings} {event}!".format(**locals())
~~~

Source: [0727-hugapi-hug.md](markdown-export/0727-hugapi-hug.md#L109) | Repository: hugapi/hug | Repository URL: https://github.com/hugapi/hug | Markdown source: README.md | SHA: 408249a7da5c80cc39924f8e2ef67e254bd58941 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~py
# filename: versioning_example.py
"""A simple example of a hug API call with versioning"""
import hug

@hug.get('/echo', versions=1)
def echo(text):
    return text


@hug.get('/echo', versions=range(2, 5))
def echo(text):
    return "Echo: {text}".format(**locals())
~~~

Source: [0727-hugapi-hug.md](markdown-export/0727-hugapi-hug.md#L176) | Repository: hugapi/hug | Repository URL: https://github.com/hugapi/hug | Markdown source: README.md | SHA: 408249a7da5c80cc39924f8e2ef67e254bd58941 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~py
@hug.get() # <- Is the hug METHOD decorator
def hello_world():
    return "Hello"
~~~

Source: [0727-hugapi-hug.md](markdown-export/0727-hugapi-hug.md#L186) | Repository: hugapi/hug | Repository URL: https://github.com/hugapi/hug | Markdown source: README.md | SHA: 408249a7da5c80cc39924f8e2ef67e254bd58941 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~py
@hug.get()
def math(number_1:int, number_2:int): #The :int after both arguments is the Type Annotation
    return number_1 + number_2
~~~

Source: [0727-hugapi-hug.md](markdown-export/0727-hugapi-hug.md#L198) | Repository: hugapi/hug | Repository URL: https://github.com/hugapi/hug | Markdown source: README.md | SHA: 408249a7da5c80cc39924f8e2ef67e254bd58941 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~py
@hug.get()
def test_time(hug_timer):
    return {'time_taken': float(hug_timer)}
~~~

Source: [0727-hugapi-hug.md](markdown-export/0727-hugapi-hug.md#L210) | Repository: hugapi/hug | Repository URL: https://github.com/hugapi/hug | Markdown source: README.md | SHA: 408249a7da5c80cc39924f8e2ef67e254bd58941 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~py
@hug.directive()
def square(value=1, **kwargs):
    '''Returns passed in parameter multiplied by itself'''
    return value * value

@hug.get()
@hug.local()
def tester(value: square=10):
    return value

tester() == 100
~~~

Source: [0727-hugapi-hug.md](markdown-export/0727-hugapi-hug.md#L226) | Repository: hugapi/hug | Repository URL: https://github.com/hugapi/hug | Markdown source: README.md | SHA: 408249a7da5c80cc39924f8e2ef67e254bd58941 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~py
@hug.directive()
def multiply(value=1, **kwargs):
    '''Returns passed in parameter multiplied by itself'''
    return value * value

@hug.get()
@hug.local()
def tester(hug_multiply=10):
    return hug_multiply

tester() == 100
~~~

Source: [0727-hugapi-hug.md](markdown-export/0727-hugapi-hug.md#L242) | Repository: hugapi/hug | Repository URL: https://github.com/hugapi/hug | Markdown source: README.md | SHA: 408249a7da5c80cc39924f8e2ef67e254bd58941 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~py
@hug.default_output_format()
def my_output_formatter(data):
    return "STRING:{0}".format(data)

@hug.get(output=hug.output_format.json)
def hello():
    return {'hello': 'world'}
~~~

Source: [0727-hugapi-hug.md](markdown-export/0727-hugapi-hug.md#L256) | Repository: hugapi/hug | Repository URL: https://github.com/hugapi/hug | Markdown source: README.md | SHA: 408249a7da5c80cc39924f8e2ef67e254bd58941 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~py
@hug.default_input_format("application/json")
def my_input_formatter(data):
    return ('Results', hug.input_format.json(data))
~~~

Source: [0740-MudBlazor-MudBlazor.md](markdown-export/0740-MudBlazor-MudBlazor.md#L64) | Repository: MudBlazor/MudBlazor | Repository URL: https://github.com/MudBlazor/MudBlazor | Markdown source: README.md | SHA: bbddb2f906779f31a7400eb380d4968d17d044f2 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~razor
@using MudBlazor
~~~

Source: [0740-MudBlazor-MudBlazor.md](markdown-export/0740-MudBlazor-MudBlazor.md#L68) | Repository: MudBlazor/MudBlazor | Repository URL: https://github.com/MudBlazor/MudBlazor | Markdown source: README.md | SHA: bbddb2f906779f31a7400eb380d4968d17d044f2 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~razor
<MudThemeProvider/>
<MudDialogProvider/>
<MudSnackbarProvider/>
~~~

Source: [0740-MudBlazor-MudBlazor.md](markdown-export/0740-MudBlazor-MudBlazor.md#L74) | Repository: MudBlazor/MudBlazor | Repository URL: https://github.com/MudBlazor/MudBlazor | Markdown source: README.md | SHA: bbddb2f906779f31a7400eb380d4968d17d044f2 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~razor
<link href="https://fonts.googleapis.com/css?family=Roboto:300,400,500,700&display=swap" rel="stylesheet" />
<link href="_content/MudBlazor/MudBlazor.min.css" rel="stylesheet" />
~~~

Source: [0740-MudBlazor-MudBlazor.md](markdown-export/0740-MudBlazor-MudBlazor.md#L79) | Repository: MudBlazor/MudBlazor | Repository URL: https://github.com/MudBlazor/MudBlazor | Markdown source: README.md | SHA: bbddb2f906779f31a7400eb380d4968d17d044f2 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~razor
<script src="_content/MudBlazor/MudBlazor.min.js"></script>
~~~

Source: [0740-MudBlazor-MudBlazor.md](markdown-export/0740-MudBlazor-MudBlazor.md#L84) | Repository: MudBlazor/MudBlazor | Repository URL: https://github.com/MudBlazor/MudBlazor | Markdown source: README.md | SHA: bbddb2f906779f31a7400eb380d4968d17d044f2 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c#
using MudBlazor.Services;
~~~

Source: [0740-MudBlazor-MudBlazor.md](markdown-export/0740-MudBlazor-MudBlazor.md#L87) | Repository: MudBlazor/MudBlazor | Repository URL: https://github.com/MudBlazor/MudBlazor | Markdown source: README.md | SHA: bbddb2f906779f31a7400eb380d4968d17d044f2 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c#
builder.Services.AddMudServices();
~~~

Source: [0740-MudBlazor-MudBlazor.md](markdown-export/0740-MudBlazor-MudBlazor.md#L92) | Repository: MudBlazor/MudBlazor | Repository URL: https://github.com/MudBlazor/MudBlazor | Markdown source: README.md | SHA: bbddb2f906779f31a7400eb380d4968d17d044f2 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~razor
<MudText Typo="Typo.h6">MudBlazor is @Text</MudText>
<MudButton Variant="Variant.Filled" Color="Color.Primary" OnClick="ButtonOnClick">@ButtonText</MudButton>

@code {
  public string Text { get; set; } = "????";
  public string ButtonText { get; set; } = "Click Me";
  public int ButtonClicked { get; set; }

  void ButtonOnClick()
  {
      ButtonClicked += 1;
      Text = $"Awesome x {ButtonClicked}";
      ButtonText = "Click Me Again";
  }
}
~~~

Source: [0750-goproxy-goproxy.cn.md](markdown-export/0750-goproxy-goproxy.cn.md#L58) | Repository: goproxy/goproxy.cn | Repository URL: https://github.com/goproxy/goproxy.cn | Markdown source: README.md | SHA: 3b7b680d5b4c423013474c7bd19176c85772081c | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~poweshell
C:\> $env:GO111MODULE = "on"
C:\> $env:GOPROXY = "https://goproxy.cn"
~~~

Source: [0760-shentao-vue-multiselect.md](markdown-export/0760-shentao-vue-multiselect.md#L70) | Repository: shentao/vue-multiselect | Repository URL: https://github.com/shentao/vue-multiselect | Markdown source: README.md | SHA: 3fb0f5e1e84700b575b96a438ea9035c4ab9669d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vue
<template>
  <div>
    <multiselect
      v-model="selected"
      :options="options">
    </multiselect>
  </div>
</template>

<script>
  import Multiselect from 'vue-multiselect'
  export default {
    components: { Multiselect },
    data () {
      return {
        selected: null,
        options: ['list', 'of', 'options']
      }
    }
  }
</script>

<style src="vue-multiselect/dist/vue-multiselect.min.css"></style>
~~~

Source: [0760-shentao-vue-multiselect.md](markdown-export/0760-shentao-vue-multiselect.md#L104) | Repository: shentao/vue-multiselect | Repository URL: https://github.com/shentao/vue-multiselect | Markdown source: README.md | SHA: 3fb0f5e1e84700b575b96a438ea9035c4ab9669d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jade
multiselect(
  :value="value",
  :options="source",
  :searchable="false",
  :close-on-select="false",
  :allow-empty="false",
  @input="updateSelected",
  label="name",
  placeholder="Select one",
  track-by="name"
)
~~~

Source: [0760-shentao-vue-multiselect.md](markdown-export/0760-shentao-vue-multiselect.md#L119) | Repository: shentao/vue-multiselect | Repository URL: https://github.com/shentao/vue-multiselect | Markdown source: README.md | SHA: 3fb0f5e1e84700b575b96a438ea9035c4ab9669d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jade
multiselect(
  v-model="value",
  :options="source",
  :close-on-select="true",
  :clear-on-select="false",
  placeholder="Select one",
  label="name",
  track-by="name"
)
~~~

Source: [0760-shentao-vue-multiselect.md](markdown-export/0760-shentao-vue-multiselect.md#L132) | Repository: shentao/vue-multiselect | Repository URL: https://github.com/shentao/vue-multiselect | Markdown source: README.md | SHA: 3fb0f5e1e84700b575b96a438ea9035c4ab9669d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jade
multiselect(
  v-model="multiValue",
  :options="source",
  :multiple="true",
  :close-on-select="true",
  placeholder="Pick some",
  label="name",
  track-by="name"
)
~~~

Source: [0760-shentao-vue-multiselect.md](markdown-export/0760-shentao-vue-multiselect.md#L146) | Repository: shentao/vue-multiselect | Repository URL: https://github.com/shentao/vue-multiselect | Markdown source: README.md | SHA: 3fb0f5e1e84700b575b96a438ea9035c4ab9669d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jade
multiselect(
  v-model="taggingSelected",
  :options="taggingOptions",
  :multiple="true",
  :taggable="true",
  @tag="addTag",
  tag-placeholder="Add this as new tag",
  placeholder="Type to search or add tag",
  label="name",
  track-by="code"
)
~~~

Source: [0760-shentao-vue-multiselect.md](markdown-export/0760-shentao-vue-multiselect.md#L173) | Repository: shentao/vue-multiselect | Repository URL: https://github.com/shentao/vue-multiselect | Markdown source: README.md | SHA: 3fb0f5e1e84700b575b96a438ea9035c4ab9669d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jade
multiselect(
  v-model="selectedCountries",
  :options="countries",
  :multiple="multiple",
  :searchable="searchable",
  @search-change="asyncFind",
  placeholder="Type to search",
  label="name"
  track-by="code"
)
  span(slot="noResult").
    Oops! No elements found. Consider changing the search query.
~~~

Source: [0772-aquasecurity-tfsec.md](markdown-export/0772-aquasecurity-tfsec.md#L69) | Repository: aquasecurity/tfsec | Repository URL: https://github.com/aquasecurity/tfsec | Markdown source: README.md | SHA: 8fa2cd0b4ee3df961fda4879e543abe6c5bde87d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cmd
choco install tfsec
~~~

Source: [0772-aquasecurity-tfsec.md](markdown-export/0772-aquasecurity-tfsec.md#L75) | Repository: aquasecurity/tfsec | Repository URL: https://github.com/aquasecurity/tfsec | Markdown source: README.md | SHA: 8fa2cd0b4ee3df961fda4879e543abe6c5bde87d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cmd
scoop install tfsec
~~~

Source: [0772-aquasecurity-tfsec.md](markdown-export/0772-aquasecurity-tfsec.md#L149) | Repository: aquasecurity/tfsec | Repository URL: https://github.com/aquasecurity/tfsec | Markdown source: README.md | SHA: 8fa2cd0b4ee3df961fda4879e543abe6c5bde87d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~terraform
resource "aws_security_group_rule" "my-rule" {
    type = "ingress"
    cidr_blocks = ["0.0.0.0/0"] #tfsec:ignore:aws-vpc-no-public-ingress-sgr
}
~~~

Source: [0772-aquasecurity-tfsec.md](markdown-export/0772-aquasecurity-tfsec.md#L158) | Repository: aquasecurity/tfsec | Repository URL: https://github.com/aquasecurity/tfsec | Markdown source: README.md | SHA: 8fa2cd0b4ee3df961fda4879e543abe6c5bde87d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~terraform
resource "aws_security_group_rule" "my-rule" {
    type = "ingress"
    #tfsec:ignore:aws-vpc-no-public-ingress-sgr
    cidr_blocks = ["0.0.0.0/0"]
}
~~~

Source: [0772-aquasecurity-tfsec.md](markdown-export/0772-aquasecurity-tfsec.md#L171) | Repository: aquasecurity/tfsec | Repository URL: https://github.com/aquasecurity/tfsec | Markdown source: README.md | SHA: 8fa2cd0b4ee3df961fda4879e543abe6c5bde87d | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~terraform
#tfsec:ignore:aws-s3-enable-bucket-encryption tfsec:ignore:aws-s3-enable-bucket-logging
resource "aws_s3_bucket" "my-bucket" {
  bucket = "foobar"
  acl    = "private"
}
~~~

Source: [0783-lancopku-pkuseg-python.md](markdown-export/0783-lancopku-pkuseg-python.md#L110) | Repository: lancopku/pkuseg-python | Repository URL: https://github.com/lancopku/pkuseg-python | Markdown source: README.md | SHA: e5e400fa8e499edd8a5389d7f9d0942905ddfa78 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~python3
import pkuseg

seg = pkuseg.pkuseg()           # 以默认配置加载模型
text = seg.cut('我爱北京天安门')  # 进行分词
print(text)
~~~

Source: [0783-lancopku-pkuseg-python.md](markdown-export/0783-lancopku-pkuseg-python.md#L119) | Repository: lancopku/pkuseg-python | Repository URL: https://github.com/lancopku/pkuseg-python | Markdown source: README.md | SHA: e5e400fa8e499edd8a5389d7f9d0942905ddfa78 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~python3
import pkuseg

seg = pkuseg.pkuseg(model_name='medicine')  # 程序会自动下载所对应的细领域模型
text = seg.cut('我爱北京天安门')              # 进行分词
print(text)
~~~

Source: [0783-lancopku-pkuseg-python.md](markdown-export/0783-lancopku-pkuseg-python.md#L128) | Repository: lancopku/pkuseg-python | Repository URL: https://github.com/lancopku/pkuseg-python | Markdown source: README.md | SHA: e5e400fa8e499edd8a5389d7f9d0942905ddfa78 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~python3
import pkuseg

seg = pkuseg.pkuseg(postag=True)  # 开启词性标注功能
text = seg.cut('我爱北京天安门')    # 进行分词和词性标注
print(text)
~~~

Source: [0783-lancopku-pkuseg-python.md](markdown-export/0783-lancopku-pkuseg-python.md#L138) | Repository: lancopku/pkuseg-python | Repository URL: https://github.com/lancopku/pkuseg-python | Markdown source: README.md | SHA: e5e400fa8e499edd8a5389d7f9d0942905ddfa78 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~python3
import pkuseg

# 对input.txt的文件分词输出到output.txt中
# 开20个进程
pkuseg.test('input.txt', 'output.txt', nthread=20)     
~~~

Source: [0791-jpillora-chisel.md](markdown-export/0791-jpillora-chisel.md#L90) | Repository: jpillora/chisel | Repository URL: https://github.com/jpillora/chisel | Markdown source: README.md | SHA: 3af60c8e1fc135c7f155673c3932c4acd6f2a3b3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~plain
$ chisel --help

  Usage: chisel [command] [--help]

  Version: X.Y.Z

  Commands:
    server - runs chisel in server mode
    client - runs chisel in client mode

  Read more:
    https://github.com/jpillora/chisel

~~~

Source: [0791-jpillora-chisel.md](markdown-export/0791-jpillora-chisel.md#L109) | Repository: jpillora/chisel | Repository URL: https://github.com/jpillora/chisel | Markdown source: README.md | SHA: 3af60c8e1fc135c7f155673c3932c4acd6f2a3b3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~plain
$ chisel server --help

  Usage: chisel server [options]

  Options:

    --host, Defines the HTTP listening host – the network interface
    (defaults the environment variable HOST and falls back to 0.0.0.0).

    --port, -p, Defines the HTTP listening port (defaults to the environment
    variable PORT and fallsback to port 8080).

    --key, (deprecated use --keygen and --keyfile instead)
    An optional string to seed the generation of a ECDSA public
    and private key pair. All communications will be secured using this
    key pair. Share the subsequent fingerprint with clients to enable detection
    of man-in-the-middle attacks (defaults to the CHISEL_KEY environment
    variable, otherwise a new key is generate each run).

    --keygen, A path to write a newly generated PEM-encoded SSH private key file.
    If users depend on your --key fingerprint, you may also include your --key to
    output your existing key. Use - (dash) to output the generated key to stdout.

    --keyfile, An optional path to a PEM-encoded SSH private key. When
    this flag is set, the --key option is ignored, and the provided private key
    is used to secure all communications. (defaults to the CHISEL_KEY_FILE
    environment variable). Since ECDSA keys are short, you may also set keyfile
    to an inline base64 private key (e.g. chisel server --keygen - | base64).

    --authfile, An optional path to a users.json file. This file should
    be an object with users defined like:
      {
        "<user:pass>": ["<addr-regex>","<addr-regex>"]
      }
    when <user> connects, their <pass> will be verified and then
    each of the remote addresses will be compared against the list
    of address regular expressions for a match. Addresses will
    always come in the form "<remote-host>:<remote-port>" for normal remotes
    and "R:<local-interface>:<local-port>" for reverse port forwarding
    remotes. This file will be automatically reloaded on change.

    --auth, An optional string representing a single user with full
    access, in the form of <user:pass>. It is equivalent to creating an
    authfile with {"<user:pass>": [""]}. If unset, it will use the
    environment variable AUTH.

    --keepalive, An optional keepalive interval. Since the underlying
    transport is HTTP, in many instances we'll be traversing through
    proxies, often these proxies will close idle connections. You must
    specify a time with a unit, for example '5s' or '2m'. Defaults
    to '25s' (set to 0s to disable).

    --backend, Specifies another HTTP server to proxy requests to when
    chisel receives a normal HTTP request. Useful for hiding chisel in
    plain sight.

    --socks5, Allow clients to access the internal SOCKS5 proxy. See
    chisel client --help for more information.

    --reverse, Allow clients to specify reverse port forwarding remotes
    in addition to normal remotes.

    --tls-key, Enables TLS and provides optional path to a PEM-encoded
    TLS private key. When this flag is set, you must also set --tls-cert,
    and you cannot set --tls-domain.

    --tls-cert, Enables TLS and provides optional path to a PEM-encoded
    TLS certificate. When this flag is set, you must also set --tls-key,
    and you cannot set --tls-domain.

    --tls-domain, Enables TLS and automatically acquires a TLS key and
    certificate using LetsEncrypt. Setting --tls-domain requires port 443.
    You may specify multiple --tls-domain flags to serve multiple domains.
    The resulting files are cached in the "$HOME/.cache/chisel" directory.
    You can modify this path by setting the CHISEL_LE_CACHE variable,
    or disable caching by setting this variable to "-". You can optionally
    provide a certificate notification email by setting CHISEL_LE_EMAIL.

    --tls-ca, a path to a PEM encoded CA certificate bundle or a directory
    holding multiple PEM encode CA certificate bundle files, which is used to 
    validate client connections. The provided CA certificates will be used 
    instead of the system roots. This is commonly used to implement mutual-TLS. 

    --pid Generate pid file in current working directory

    -v, Enable verbose logging

    --help, This help text

  Signals:
    The chisel process is listening for:
      a SIGUSR2 to print process stats, and
      a SIGHUP to short-circuit the client reconnect timer

  Version:
    X.Y.Z

  Read more:
    https://github.com/jpillora/chisel

~~~

Source: [0791-jpillora-chisel.md](markdown-export/0791-jpillora-chisel.md#L215) | Repository: jpillora/chisel | Repository URL: https://github.com/jpillora/chisel | Markdown source: README.md | SHA: 3af60c8e1fc135c7f155673c3932c4acd6f2a3b3 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~plain
$ chisel client --help

  Usage: chisel client [options] <server> <remote> [remote] [remote] ...

  <server> is the URL to the chisel server.

  <remote>s are remote connections tunneled through the server, each of
  which come in the form:

    <local-host>:<local-port>:<remote-host>:<remote-port>/<protocol>

    ■ local-host defaults to 0.0.0.0 (all interfaces).
    ■ local-port defaults to remote-port.
    ■ remote-port is required*.
    ■ remote-host defaults to 0.0.0.0 (server localhost).
    ■ protocol defaults to tcp.

  which shares <remote-host>:<remote-port> from the server to the client
  as <local-host>:<local-port>, or:

    R:<local-interface>:<local-port>:<remote-host>:<remote-port>/<protocol>

  which does reverse port forwarding, sharing <remote-host>:<remote-port>
  from the client to the server's <local-interface>:<local-port>.

    example remotes

      3000
      example.com:3000
      3000:google.com:80
      192.168.0.5:3000:google.com:80
      socks
      5000:socks
      R:2222:localhost:22
      R:socks
      R:5000:socks
      stdio:example.com:22
      1.1.1.1:53/udp

    When the chisel server has --socks5 enabled, remotes can
    specify "socks" in place of remote-host and remote-port.
    The default local host and port for a "socks" remote is
    127.0.0.1:1080. Connections to this remote will terminate
    at the server's internal SOCKS5 proxy.

    When the chisel server has --reverse enabled, remotes can
    be prefixed with R to denote that they are reversed. That
    is, the server will listen and accept connections, and they
    will be proxied through the client which specified the remote.
    Reverse remotes specifying "R:socks" will listen on the server's
    default socks port (1080) and terminate the connection at the
    client's internal SOCKS5 proxy.

    When stdio is used as local-host, the tunnel will connect standard
    input/output of this program with the remote. This is useful when 
    combined with ssh ProxyCommand. You can use
      ssh -o ProxyCommand='chisel client chiselserver stdio:%h:%p' \
          user@example.com
    to connect to an SSH server through the tunnel.

  Options:

    --fingerprint, A *strongly recommended* fingerprint string
    to perform host-key validation against the server's public key.
	Fingerprint mismatches will close the connection.
	Fingerprints are generated by hashing the ECDSA public key using
	SHA256 and encoding the result in base64.
	Fingerprints must be 44 characters containing a trailing equals (=).

    --auth, An optional username and password (client authentication)
    in the form: "<user>:<pass>". These credentials are compared to
    the credentials inside the server's --authfile. defaults to the
    AUTH environment variable.

    --keepalive, An optional keepalive interval. Since the underlying
    transport is HTTP, in many instances we'll be traversing through
    proxies, often these proxies will close idle connections. You must
    specify a time with a unit, for example '5s' or '2m'. Defaults
    to '25s' (set to 0s to disable).

    --max-retry-count, Maximum number of times to retry before exiting.
    Defaults to unlimited.

    --max-retry-interval, Maximum wait time before retrying after a
    disconnection. Defaults to 5 minutes.

    --proxy, An optional HTTP CONNECT or SOCKS5 proxy which will be
    used to reach the chisel server. Authentication can be specified
    inside the URL.
    For example, http://admin:password@my-server.com:8081
            or: socks://admin:password@my-server.com:1080

    --header, Set a custom header in the form "HeaderName: HeaderContent".
    Can be used multiple times. (e.g --header "Foo: Bar" --header "Hello: World")

    --hostname, Optionally set the 'Host' header (defaults to the host
    found in the server url).

    --sni, Override the ServerName when using TLS (defaults to the 
    hostname).

    --tls-ca, An optional root certificate bundle used to verify the
    chisel server. Only valid when connecting to the server with
    "https" or "wss". By default, the operating system CAs will be used.

    --tls-skip-verify, Skip server TLS certificate verification of
    chain and host name (if TLS is used for transport connections to
    server). If set, client accepts any TLS certificate presented by
    the server and any host name in that certificate. This only affects
    transport https (wss) connection. Chisel server's public key
    may be still verified (see --fingerprint) after inner connection
    is established.

    --tls-key, a path to a PEM encoded private key used for client 
    authentication (mutual-TLS).

    --tls-cert, a path to a PEM encoded certificate matching the provided 
    private key. The certificate must have client authentication 
    enabled (mutual-TLS).

    --pid Generate pid file in current working directory

    -v, Enable verbose logging

    --help, This help text

  Signals:
    The chisel process is listening for:
      a SIGUSR2 to print process stats, and
      a SIGHUP to short-circuit the client reconnect timer

  Version:
    X.Y.Z

  Read more:
    https://github.com/jpillora/chisel

~~~

Source: [0793-lucidrains-DALLE2-pytorch.md](markdown-export/0793-lucidrains-DALLE2-pytorch.md#L1136) | Repository: lucidrains/DALLE2-pytorch | Repository URL: https://github.com/lucidrains/DALLE2-pytorch | Markdown source: README.md | SHA: 6a859734bd3e31565cfd0b4c54c24ff7dfbe60ac | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bibtex
@misc{ramesh2022,
    title   = {Hierarchical Text-Conditional Image Generation with CLIP Latents}, 
    author  = {Aditya Ramesh et al},
    year    = {2022}
}
~~~

Source: [0793-lucidrains-DALLE2-pytorch.md](markdown-export/0793-lucidrains-DALLE2-pytorch.md#L1144) | Repository: lucidrains/DALLE2-pytorch | Repository URL: https://github.com/lucidrains/DALLE2-pytorch | Markdown source: README.md | SHA: 6a859734bd3e31565cfd0b4c54c24ff7dfbe60ac | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bibtex
@misc{crowson2022,
    author  = {Katherine Crowson},
    url     = {https://twitter.com/rivershavewings}
}
~~~

Source: [0793-lucidrains-DALLE2-pytorch.md](markdown-export/0793-lucidrains-DALLE2-pytorch.md#L1151) | Repository: lucidrains/DALLE2-pytorch | Repository URL: https://github.com/lucidrains/DALLE2-pytorch | Markdown source: README.md | SHA: 6a859734bd3e31565cfd0b4c54c24ff7dfbe60ac | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bibtex
@misc{rombach2021highresolution,
    title   = {High-Resolution Image Synthesis with Latent Diffusion Models}, 
    author  = {Robin Rombach and Andreas Blattmann and Dominik Lorenz and Patrick Esser and Björn Ommer},
    year    = {2021},
    eprint  = {2112.10752},
    archivePrefix = {arXiv},
    primaryClass = {cs.CV}
}
~~~

Source: [0793-lucidrains-DALLE2-pytorch.md](markdown-export/0793-lucidrains-DALLE2-pytorch.md#L1162) | Repository: lucidrains/DALLE2-pytorch | Repository URL: https://github.com/lucidrains/DALLE2-pytorch | Markdown source: README.md | SHA: 6a859734bd3e31565cfd0b4c54c24ff7dfbe60ac | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~bibtex
@article{shen2019efficient,
    author  = {Zhuoran Shen and Mingyuan Zhang and Haiyu Zhao and Shuai Yi and Hongsheng Li},
    title   = {Efficient Attention: Attention with Linear Complexities},
    journal = {CoRR},
    year    = {2018},
    url     = {http://arxiv.org/abs/1812.01243},
}
~~~

Source: [0808-drogonframework-drogon.md](markdown-export/0808-drogonframework-drogon.md#L46) | Repository: drogonframework/drogon | Repository URL: https://github.com/drogonframework/drogon | Markdown source: README.md | SHA: c06e317d161dd2a70de6b386e1a41b99dfd252ed | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c++
#include <drogon/drogon.h>
using namespace drogon;
int main()
{
    app().setLogPath("./")
         .setLogLevel(trantor::Logger::kWarn)
         .addListener("0.0.0.0", 80)
         .setThreadNum(16)
         .enableRunAsDaemon()
         .run();
}
~~~

Source: [0808-drogonframework-drogon.md](markdown-export/0808-drogonframework-drogon.md#L62) | Repository: drogonframework/drogon | Repository URL: https://github.com/drogonframework/drogon | Markdown source: README.md | SHA: c06e317d161dd2a70de6b386e1a41b99dfd252ed | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c++
#include <drogon/drogon.h>
using namespace drogon;
int main()
{
    app().loadConfigFile("./config.json").run();
}
~~~

Source: [0808-drogonframework-drogon.md](markdown-export/0808-drogonframework-drogon.md#L73) | Repository: drogonframework/drogon | Repository URL: https://github.com/drogonframework/drogon | Markdown source: README.md | SHA: c06e317d161dd2a70de6b386e1a41b99dfd252ed | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c++
app().registerHandler("/test?username={name}",
                    [](const HttpRequestPtr& req,
                       std::function<void (const HttpResponsePtr &)> &&callback,
                       const std::string &name)
                    {
                        Json::Value json;
                        json["result"]="ok";
                        json["message"]=std::string("hello,")+name;
                        auto resp=HttpResponse::newHttpJsonResponse(json);
                        callback(resp);
                    },
                    {Get,"LoginFilter"});
~~~

Source: [0808-drogonframework-drogon.md](markdown-export/0808-drogonframework-drogon.md#L90) | Repository: drogonframework/drogon | Repository URL: https://github.com/drogonframework/drogon | Markdown source: README.md | SHA: c06e317d161dd2a70de6b386e1a41b99dfd252ed | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c++
/// The TestCtrl.h file
#pragma once
#include <drogon/HttpSimpleController.h>
using namespace drogon;
class TestCtrl:public drogon::HttpSimpleController<TestCtrl>
{
public:
    void asyncHandleHttpRequest(const HttpRequestPtr& req, std::function<void (const HttpResponsePtr &)> &&callback) override;
    PATH_LIST_BEGIN
    PATH_ADD("/test",Get);
    PATH_LIST_END
};

/// The TestCtrl.cc file
#include "TestCtrl.h"
void TestCtrl::asyncHandleHttpRequest(const HttpRequestPtr& req,
                                      std::function<void (const HttpResponsePtr &)> &&callback)
{
    //write your application logic here
    auto resp = HttpResponse::newHttpResponse();
    resp->setBody("<p>Hello, world!</p>");
    resp->setExpiredTime(0);
    callback(resp);
}
~~~

Source: [0808-drogonframework-drogon.md](markdown-export/0808-drogonframework-drogon.md#L121) | Repository: drogonframework/drogon | Repository URL: https://github.com/drogonframework/drogon | Markdown source: README.md | SHA: c06e317d161dd2a70de6b386e1a41b99dfd252ed | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c++
/// The header file
#pragma once
#include <drogon/HttpSimpleController.h>
using namespace drogon;
class JsonCtrl : public drogon::HttpSimpleController<JsonCtrl>
{
  public:
    void asyncHandleHttpRequest(const HttpRequestPtr &req, std::function<void(const HttpResponsePtr &)> &&callback) override;
    PATH_LIST_BEGIN
    //list path definitions here;
    PATH_ADD("/json", Get);
    PATH_LIST_END
};

/// The source file
#include "JsonCtrl.h"
void JsonCtrl::asyncHandleHttpRequest(const HttpRequestPtr &req,
                                      std::function<void(const HttpResponsePtr &)> &&callback)
{
    Json::Value ret;
    ret["message"] = "Hello, World!";
    auto resp = HttpResponse::newHttpJsonResponse(ret);
    callback(resp);
}
~~~

Source: [0808-drogonframework-drogon.md](markdown-export/0808-drogonframework-drogon.md#L150) | Repository: drogonframework/drogon | Repository URL: https://github.com/drogonframework/drogon | Markdown source: README.md | SHA: c06e317d161dd2a70de6b386e1a41b99dfd252ed | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c++
/// The header file
#pragma once
#include <drogon/HttpController.h>
using namespace drogon;
namespace api
{
namespace v1
{
class User : public drogon::HttpController<User>
{
  public:
    METHOD_LIST_BEGIN
    //use METHOD_ADD to add your custom processing function here;
    METHOD_ADD(User::getInfo, "/{id}", Get);                  //path is /api/v1/User/{arg1}
    METHOD_ADD(User::getDetailInfo, "/{id}/detailinfo", Get);  //path is /api/v1/User/{arg1}/detailinfo
    METHOD_ADD(User::newUser, "/{name}", Post);                 //path is /api/v1/User/{arg1}
    METHOD_LIST_END
    //your declaration of processing function maybe like this:
    void getInfo(const HttpRequestPtr &req, std::function<void(const HttpResponsePtr &)> &&callback, int userId) const;
    void getDetailInfo(const HttpRequestPtr &req, std::function<void(const HttpResponsePtr &)> &&callback, int userId) const;
    void newUser(const HttpRequestPtr &req, std::function<void(const HttpResponsePtr &)> &&callback, std::string &&userName);
  public:
    User()
    {
        LOG_DEBUG << "User constructor!";
    }
};
} // namespace v1
} // namespace api
~~~

Source: [0808-drogonframework-drogon.md](markdown-export/0808-drogonframework-drogon.md#L192) | Repository: drogonframework/drogon | Repository URL: https://github.com/drogonframework/drogon | Markdown source: README.md | SHA: c06e317d161dd2a70de6b386e1a41b99dfd252ed | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cmake
set(CMAKE_SYSTEM_NAME Linux)
set(CMAKE_SYSTEM_PROCESSOR arm)
~~~

Source: [0809-BuilderIO-mitosis.md](markdown-export/0809-BuilderIO-mitosis.md#L60) | Repository: BuilderIO/mitosis | Repository URL: https://github.com/BuilderIO/mitosis | Markdown source: README.MD | SHA: 968bdaebaaf94103b9af638825a31248a8fe4a0f | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsonc
// tsconfig.json
{
  "compilerOptions": {
    "jsx": "preserve",
    "jsxImportSource": "@builder.io/mitosis"
  }
}
~~~

Source: [0813-drduh-YubiKey-Guide.md](markdown-export/0813-drduh-YubiKey-Guide.md#L294) | Repository: drduh/YubiKey-Guide | Repository URL: https://github.com/drduh/YubiKey-Guide | Markdown source: README.md | SHA: e79930fd8ab8de8880991d4b7489cc8fb38cc9e8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~nix
# yubikey-installer.nix
let
  configuration = { config, lib, pkgs, ... }:
    with pkgs;
    let
      src = fetchGit "https://github.com/drduh/YubiKey-Guide";

      guide = "${src}/README.md";

      contrib = "${src}/contrib";

      drduhConfig = fetchGit "https://github.com/drduh/config";

      gpg-conf = "${drduhConfig}/gpg.conf";

      xserverCfg = config.services.xserver;

      pinentryFlavour = if xserverCfg.desktopManager.lxqt.enable || xserverCfg.desktopManager.plasma5.enable then
        "qt"
      else if xserverCfg.desktopManager.xfce.enable then
        "gtk2"
      else if xserverCfg.enable || config.programs.sway.enable then
        "gnome3"
      else
        "curses";

      # Instead of hard-coding the pinentry program, chose the appropriate one
      # based on the environment of the image the user has chosen to build.
      gpg-agent-conf = runCommand "gpg-agent.conf" {} ''
        sed '/pinentry-program/d' ${drduhConfig}/gpg-agent.conf > $out
        echo "pinentry-program ${pinentry.${pinentryFlavour}}/bin/pinentry" >> $out
      '';

      view-yubikey-guide = writeShellScriptBin "view-yubikey-guide" ''
        viewer="$(type -P xdg-open || true)"
        if [ -z "$viewer" ]; then
          viewer="${glow}/bin/glow -p"
        fi
        exec $viewer "${guide}"
      '';

      shortcut = makeDesktopItem {
        name = "yubikey-guide";
        icon = "${yubikey-manager-qt}/share/ykman-gui/icons/ykman.png";
        desktopName = "drduh's YubiKey Guide";
        genericName = "Guide to using YubiKey for GPG and SSH";
        comment = "Open the guide in a reader program";
        categories = [ "Documentation" ];
        exec = "${view-yubikey-guide}/bin/view-yubikey-guide";
      };

      yubikey-guide = symlinkJoin {
        name = "yubikey-guide";
        paths = [ view-yubikey-guide shortcut ];
      };

    in {
      nixpkgs.overlays = [
        # hopenpgp-tools in nixpkgs 23.05 is out-of-date and has a broken build
        (final: prev: {
          haskellPackages = prev.haskellPackages.override {
            overrides = hsFinal: hsPrev:
              let
                optparse-applicative =
                  final.haskell.lib.overrideCabal hsPrev.optparse-applicative
                  (oldAttrs: {
                    version = "0.18.1.0";
                    sha256 =
                      "sha256-Y4EatP0m6Cm4hoNkMlqIvjrMeYGfW7UAWy3TuWHsxJE=";
                    libraryHaskellDepends =
                      (oldAttrs.libraryHaskellDepends or [ ])
                      ++ (with hsFinal; [
                        text
                        prettyprinter
                        prettyprinter-ansi-terminal
                      ]);
                  });
                hopenpgp-tools =
                  (final.haskell.lib.overrideCabal hsPrev.hopenpgp-tools
                    (oldAttrs: {
                      version = "0.23.8";
                      sha256 =
                        "sha256-FYvlVE0o/LOYk3a2rucAqm7tg5D/uNQRRrCu/wlDNAE=";
                      broken = false;
                    })).override { inherit optparse-applicative; };
              in { inherit hopenpgp-tools; };
          };
        })
      ];

      isoImage.isoBaseName = lib.mkForce "nixos-yubikey";
      # Uncomment this to disable compression and speed up image creation time
      #isoImage.squashfsCompression = "gzip -Xcompression-level 1";

      # Always copytoram so that, if the image is booted from, e.g., a
      # USB stick, nothing is mistakenly written to persistent storage.
      boot.kernelParams = [ "copytoram" ];
      # Secure defaults
      boot.tmp.cleanOnBoot = true;
      boot.kernel.sysctl = { "kernel.unprivileged_bpf_disabled" = 1; };

      services.pcscd.enable = true;
      services.udev.packages = [ yubikey-personalization ];

      programs = {
        ssh.startAgent = false;
        gnupg.agent = {
          enable = true;
          enableSSHSupport = true;
        };
      };

      environment.systemPackages = [
        # Tools for backing up keys
        paperkey
        pgpdump
        parted
        cryptsetup

        # Yubico's official tools
        yubikey-manager
        yubikey-manager-qt
        yubikey-personalization
        yubikey-personalization-gui
        yubico-piv-tool
        yubioath-flutter

        # Testing
        ent
        (haskell.lib.justStaticExecutables haskellPackages.hopenpgp-tools)

        # Password generation tools
        diceware
        pwgen

        # Miscellaneous tools that might be useful beyond the scope of the guide
        cfssl
        pcsctools

        # This guide itself (run `view-yubikey-guide` on the terminal to open it
        # in a non-graphical environment).
        yubikey-guide
      ];

      # Disable networking so the system is air-gapped
      # Comment all of these lines out if you'll need internet access
      boot.initrd.network.enable = false;
      networking.dhcpcd.enable = false;
      networking.dhcpcd.allowInterfaces = [];
      networking.interfaces = {};
      networking.firewall.enable = true;
      networking.useDHCP = false;
      networking.useNetworkd = false;
      networking.wireless.enable = false;
      networking.networkmanager.enable = lib.mkForce false;

      # Unset history so it's never stored
      # Set GNUPGHOME to an ephemeral location and configure GPG with the
      # guide's recommended settings.
      environment.interactiveShellInit = ''
        unset HISTFILE
        export GNUPGHOME="/run/user/$(id -u)/gnupg"
        if [ ! -d "$GNUPGHOME" ]; then
          echo "Creating \$GNUPGHOME…"
          install --verbose -m=0700 --directory="$GNUPGHOME"
        fi
        [ ! -f "$GNUPGHOME/gpg.conf" ] && cp --verbose ${gpg-conf} "$GNUPGHOME/gpg.conf"
        [ ! -f "$GNUPGHOME/gpg-agent.conf" ] && cp --verbose ${gpg-agent-conf} "$GNUPGHOME/gpg-agent.conf"
        echo "\$GNUPGHOME is \"$GNUPGHOME\""
      '';

      # Copy the contents of contrib to the home directory, add a shortcut to
      # the guide on the desktop, and link to the whole repo in the documents
      # folder.
      system.activationScripts.yubikeyGuide = let
        homeDir = "/home/nixos/";
        desktopDir = homeDir + "Desktop/";
        documentsDir = homeDir + "Documents/";
      in ''
        mkdir -p ${desktopDir} ${documentsDir}
        chown nixos ${homeDir} ${desktopDir} ${documentsDir}

        cp -R ${contrib}/* ${homeDir}
        ln -sf ${yubikey-guide}/share/applications/yubikey-guide.desktop ${desktopDir}
        ln -sfT ${src} ${documentsDir}/YubiKey-Guide
      '';
    };

  nixos = import <nixpkgs/nixos/release.nix> {
    inherit configuration;
    supportedSystems = [ "x86_64-linux" ];
  };

  # Choose the one you like:
  #nixos-yubikey = nixos.iso_minimal; # No graphical environment
  #nixos-yubikey = nixos.iso_gnome;
  nixos-yubikey = nixos.iso_plasma5;

in {
  inherit nixos-yubikey;
}
~~~

Source: [0813-drduh-YubiKey-Guide.md](markdown-export/0813-drduh-YubiKey-Guide.md#L2384) | Repository: drduh/YubiKey-Guide | Repository URL: https://github.com/drduh/YubiKey-Guide | Markdown source: README.md | SHA: e79930fd8ab8de8880991d4b7489cc8fb38cc9e8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~fish
set -x GPG_TTY (tty)
set -x SSH_AUTH_SOCK (gpgconf --list-dirs agent-ssh-socket)
gpgconf --launch gpg-agent
~~~

Source: [0823-logaretm-vee-validate.md](markdown-export/0823-logaretm-vee-validate.md#L84) | Repository: logaretm/vee-validate | Repository URL: https://github.com/logaretm/vee-validate | Markdown source: README.md | SHA: bcf997608b3bf0fceca5bbfbcddedd18b5d4d209 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vue
<script setup>
import { useForm } from 'vee-validate';

// Validation, or use `yup` or `zod`
function required(value) {
  return value ? true : 'This field is required';
}

// Create the form
const { defineField, handleSubmit, errors } = useForm({
  validationSchema: {
    field: required,
  },
});

// Define fields
const [field, fieldProps] = defineField('field');

// Submit handler
const onSubmit = handleSubmit(values => {
  // Submit to API
  console.log(values);
});
</script>

<template>
  <form @submit="onSubmit">
    <input v-model="field" v-bind="fieldProps" />
    <span>{{ errors.field }}</span>

    <button>Submit</button>
  </form>
</template>
~~~

Source: [0823-logaretm-vee-validate.md](markdown-export/0823-logaretm-vee-validate.md#L126) | Repository: logaretm/vee-validate | Repository URL: https://github.com/logaretm/vee-validate | Markdown source: README.md | SHA: bcf997608b3bf0fceca5bbfbcddedd18b5d4d209 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vue
<script setup>
import { Field, Form } from 'vee-validate';

// Validation, or use `yup` or `zod`
function required(value) {
  return value ? true : 'This field is required';
}

// Submit handler
function onSubmit(values) {
  // Submit to API
  console.log(values);
}
</script>

<template>
  <Form v-slot="{ errors }" @submit="onSubmit">
    <Field name="field" :rules="required" />

    <span>{{ errors.field }}</span>

    <button>Submit</button>
  </Form>
</template>
~~~

Source: [0826-SpotX-Official-SpotX.md](markdown-export/0826-SpotX-Official-SpotX.md#L47) | Repository: SpotX-Official/SpotX | Repository URL: https://github.com/SpotX-Official/SpotX | Markdown source: README.md | SHA: 60331c0219d516aad4333e06c63f24ad4456a730 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps1
iex "& { $(iwr -useb 'https://raw.githubusercontent.com/SpotX-Official/spotx-official.github.io/main/run.ps1') } -new_theme"
~~~

Source: [0826-SpotX-Official-SpotX.md](markdown-export/0826-SpotX-Official-SpotX.md#L53) | Repository: SpotX-Official/SpotX | Repository URL: https://github.com/SpotX-Official/SpotX | Markdown source: README.md | SHA: 60331c0219d516aad4333e06c63f24ad4456a730 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps1
iex "& { $(iwr -useb 'https://spotx-official.github.io/run.ps1') } -m -new_theme"
~~~

Source: [0826-SpotX-Official-SpotX.md](markdown-export/0826-SpotX-Official-SpotX.md#L77) | Repository: SpotX-Official/SpotX | Repository URL: https://github.com/SpotX-Official/SpotX | Markdown source: README.md | SHA: 60331c0219d516aad4333e06c63f24ad4456a730 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps1
iex "& { $(iwr -useb 'https://raw.githubusercontent.com/SpotX-Official/spotx-official.github.io/main/run.ps1') } -v 1.2.13.661.ga588f749-4064 -confirm_spoti_recomended_over -block_update_on"
~~~

Source: [0826-SpotX-Official-SpotX.md](markdown-export/0826-SpotX-Official-SpotX.md#L83) | Repository: SpotX-Official/SpotX | Repository URL: https://github.com/SpotX-Official/SpotX | Markdown source: README.md | SHA: 60331c0219d516aad4333e06c63f24ad4456a730 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps1
iex "& { $(iwr -useb 'https://spotx-official.github.io/run.ps1') } -m -v 1.2.13.661.ga588f749-4064 -confirm_spoti_recomended_over -block_update_on"
~~~

Source: [0826-SpotX-Official-SpotX.md](markdown-export/0826-SpotX-Official-SpotX.md#L112) | Repository: SpotX-Official/SpotX | Repository URL: https://github.com/SpotX-Official/SpotX | Markdown source: README.md | SHA: 60331c0219d516aad4333e06c63f24ad4456a730 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps1
iex "& { $(iwr -useb 'https://raw.githubusercontent.com/SpotX-Official/spotx-official.github.io/main/run.ps1') } -confirm_uninstall_ms_spoti -confirm_spoti_recomended_over -podcasts_off -block_update_on -start_spoti -new_theme -adsections_off -lyrics_stat spotify"
~~~

Source: [0826-SpotX-Official-SpotX.md](markdown-export/0826-SpotX-Official-SpotX.md#L118) | Repository: SpotX-Official/SpotX | Repository URL: https://github.com/SpotX-Official/SpotX | Markdown source: README.md | SHA: 60331c0219d516aad4333e06c63f24ad4456a730 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps1
iex "& { $(iwr -useb 'https://spotx-official.github.io/run.ps1') } -m -confirm_uninstall_ms_spoti -confirm_spoti_recomended_over -podcasts_off -block_update_on -start_spoti -new_theme -adsections_off -lyrics_stat spotify"
~~~

Source: [0826-SpotX-Official-SpotX.md](markdown-export/0826-SpotX-Official-SpotX.md#L144) | Repository: SpotX-Official/SpotX | Repository URL: https://github.com/SpotX-Official/SpotX | Markdown source: README.md | SHA: 60331c0219d516aad4333e06c63f24ad4456a730 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps1
iex "& { $(iwr -useb 'https://raw.githubusercontent.com/SpotX-Official/spotx-official.github.io/main/run.ps1') } -premium -new_theme"
~~~

Source: [0826-SpotX-Official-SpotX.md](markdown-export/0826-SpotX-Official-SpotX.md#L150) | Repository: SpotX-Official/SpotX | Repository URL: https://github.com/SpotX-Official/SpotX | Markdown source: README.md | SHA: 60331c0219d516aad4333e06c63f24ad4456a730 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ps1
iex "& { $(iwr -useb 'https://spotx-official.github.io/run.ps1') } -m -premium -new_theme"
~~~

Source: [0827-PatrickJS-MFE-starter.md](markdown-export/0827-PatrickJS-MFE-starter.md#L283) | Repository: PatrickJS/MFE-starter | Repository URL: https://github.com/PatrickJS/MFE-starter | Markdown source: README.md | SHA: c14c84b6ad90df4171d0eccdf02becb478406e7f | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~es6
import '@types/gapi.youtube';
import '@types/gapi';
import '@types/youtube';
~~~

Source: [0827-PatrickJS-MFE-starter.md](markdown-export/0827-PatrickJS-MFE-starter.md#L495) | Repository: PatrickJS/MFE-starter | Repository URL: https://github.com/PatrickJS/MFE-starter | Markdown source: README.md | SHA: c14c84b6ad90df4171d0eccdf02becb478406e7f | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~es6
sonarQubeUnitReporter: {
  sonarQubeVersion: '6.x',
}
~~~

Source: [0837-ksky521-nodeppt.md](markdown-export/0837-ksky521-nodeppt.md#L112) | Repository: ksky521/nodeppt | Repository URL: https://github.com/ksky521/nodeppt | Markdown source: README.md | SHA: d295e9930e06855f1676f31259e8b62047cfb641 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~echarts
{
    xAxis: {
        type: 'category',
        data: ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun']
    },
    yAxis: {
        type: 'value'
    },
    series: [{
        data: [820, 932, 901, 934, 1290, 1330, 1320],
        type: 'line'
    }]
}
~~~

Source: [0837-ksky521-nodeppt.md](markdown-export/0837-ksky521-nodeppt.md#L133) | Repository: ksky521/nodeppt | Repository URL: https://github.com/ksky521/nodeppt | Markdown source: README.md | SHA: d295e9930e06855f1676f31259e8b62047cfb641 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~mermaid
sequenceDiagram
    Alice ->> Bob: Hello Bob, how are you?
    Bob-->>John: How about you John?
    Bob--x Alice: I am good thanks!
    Bob-x John: I am good thanks!
    Note right of John: Bob thinks a long<br/>long time, so long<br/>that the text does<br/>not fit on a row.

    Bob-->Alice: Checking with John...
    Alice->John: Yes... John, how are you?
~~~

Source: [0837-ksky521-nodeppt.md](markdown-export/0837-ksky521-nodeppt.md#L215) | Repository: ksky521/nodeppt | Repository URL: https://github.com/ksky521/nodeppt | Markdown source: README.md | SHA: d295e9930e06855f1676f31259e8b62047cfb641 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~markdown
# header {.style-me.class2}

paragraph {data-toggle=modal}
~~~

Source: [0837-ksky521-nodeppt.md](markdown-export/0837-ksky521-nodeppt.md#L228) | Repository: ksky521/nodeppt | Repository URL: https://github.com/ksky521/nodeppt | Markdown source: README.md | SHA: d295e9930e06855f1676f31259e8b62047cfb641 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~markdown
Use the css-module green on this paragraph. {.text-intro}
~~~

Source: [0837-ksky521-nodeppt.md](markdown-export/0837-ksky521-nodeppt.md#L238) | Repository: ksky521/nodeppt | Repository URL: https://github.com/ksky521/nodeppt | Markdown source: README.md | SHA: d295e9930e06855f1676f31259e8b62047cfb641 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~markdown
-   list item **bold** {.red}
~~~

Source: [0837-ksky521-nodeppt.md](markdown-export/0837-ksky521-nodeppt.md#L250) | Repository: ksky521/nodeppt | Repository URL: https://github.com/ksky521/nodeppt | Markdown source: README.md | SHA: d295e9930e06855f1676f31259e8b62047cfb641 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~markdown
-   list item **bold**
    {.red}
~~~

Source: [0837-ksky521-nodeppt.md](markdown-export/0837-ksky521-nodeppt.md#L267) | Repository: ksky521/nodeppt | Repository URL: https://github.com/ksky521/nodeppt | Markdown source: README.md | SHA: d295e9930e06855f1676f31259e8b62047cfb641 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~markdown
!![](https://webslides.tv/static/images/iphone.png .size-50.alignleft)
~~~

Source: [0837-ksky521-nodeppt.md](markdown-export/0837-ksky521-nodeppt.md#L277) | Repository: ksky521/nodeppt | Repository URL: https://github.com/ksky521/nodeppt | Markdown source: README.md | SHA: d295e9930e06855f1676f31259e8b62047cfb641 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~markdown
!![figure](https://webslides.tv/static/images/setup.png .aligncenter)
~~~

Source: [0837-ksky521-nodeppt.md](markdown-export/0837-ksky521-nodeppt.md#L291) | Repository: ksky521/nodeppt | Repository URL: https://github.com/ksky521/nodeppt | Markdown source: README.md | SHA: d295e9930e06855f1676f31259e8b62047cfb641 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~markdown
[普通按钮](){.button} [圆角普通按钮](){.button.radius}

[空心](){.button.ghost} [:fa-github: 前面带 icon](){.button}
~~~

Source: [0837-ksky521-nodeppt.md](markdown-export/0837-ksky521-nodeppt.md#L338) | Repository: ksky521/nodeppt | Repository URL: https://github.com/ksky521/nodeppt | Markdown source: README.md | SHA: d295e9930e06855f1676f31259e8b62047cfb641 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~markdown
:::div {.content-left}

## title

:::
~~~

Source: [0869-fantasyland-fantasy-land.md](markdown-export/0869-fantasyland-fantasy-land.md#L147) | Repository: fantasyland/fantasy-land | Repository URL: https://github.com/fantasyland/fantasy-land | Markdown source: README.md | SHA: 8096fb46c71d804be129f261958f483efd821bae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~hs
fantasy-land/equals :: Setoid a => a ~> a -> Boolean
~~~

Source: [0869-fantasyland-fantasy-land.md](markdown-export/0869-fantasyland-fantasy-land.md#L176) | Repository: fantasyland/fantasy-land | Repository URL: https://github.com/fantasyland/fantasy-land | Markdown source: README.md | SHA: 8096fb46c71d804be129f261958f483efd821bae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~hs
fantasy-land/lte :: Ord a => a ~> a -> Boolean
~~~

Source: [0869-fantasyland-fantasy-land.md](markdown-export/0869-fantasyland-fantasy-land.md#L200) | Repository: fantasyland/fantasy-land | Repository URL: https://github.com/fantasyland/fantasy-land | Markdown source: README.md | SHA: 8096fb46c71d804be129f261958f483efd821bae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~hs
fantasy-land/compose :: Semigroupoid c => c i j ~> c j k -> c i k
~~~

Source: [0869-fantasyland-fantasy-land.md](markdown-export/0869-fantasyland-fantasy-land.md#L228) | Repository: fantasyland/fantasy-land | Repository URL: https://github.com/fantasyland/fantasy-land | Markdown source: README.md | SHA: 8096fb46c71d804be129f261958f483efd821bae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~hs
fantasy-land/id :: Category c => () -> c a a
~~~

Source: [0869-fantasyland-fantasy-land.md](markdown-export/0869-fantasyland-fantasy-land.md#L252) | Repository: fantasyland/fantasy-land | Repository URL: https://github.com/fantasyland/fantasy-land | Markdown source: README.md | SHA: 8096fb46c71d804be129f261958f483efd821bae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~hs
fantasy-land/concat :: Semigroup a => a ~> a -> a
~~~

Source: [0869-fantasyland-fantasy-land.md](markdown-export/0869-fantasyland-fantasy-land.md#L280) | Repository: fantasyland/fantasy-land | Repository URL: https://github.com/fantasyland/fantasy-land | Markdown source: README.md | SHA: 8096fb46c71d804be129f261958f483efd821bae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~hs
fantasy-land/empty :: Monoid m => () -> m
~~~

Source: [0869-fantasyland-fantasy-land.md](markdown-export/0869-fantasyland-fantasy-land.md#L308) | Repository: fantasyland/fantasy-land | Repository URL: https://github.com/fantasyland/fantasy-land | Markdown source: README.md | SHA: 8096fb46c71d804be129f261958f483efd821bae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~hs
fantasy-land/invert :: Group g => g ~> () -> g
~~~

Source: [0869-fantasyland-fantasy-land.md](markdown-export/0869-fantasyland-fantasy-land.md#L330) | Repository: fantasyland/fantasy-land | Repository URL: https://github.com/fantasyland/fantasy-land | Markdown source: README.md | SHA: 8096fb46c71d804be129f261958f483efd821bae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~hs
fantasy-land/filter :: Filterable f => f a ~> (a -> Boolean) -> f a
~~~

Source: [0869-fantasyland-fantasy-land.md](markdown-export/0869-fantasyland-fantasy-land.md#L356) | Repository: fantasyland/fantasy-land | Repository URL: https://github.com/fantasyland/fantasy-land | Markdown source: README.md | SHA: 8096fb46c71d804be129f261958f483efd821bae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~hs
fantasy-land/map :: Functor f => f a ~> (a -> b) -> f b
~~~

Source: [0869-fantasyland-fantasy-land.md](markdown-export/0869-fantasyland-fantasy-land.md#L384) | Repository: fantasyland/fantasy-land | Repository URL: https://github.com/fantasyland/fantasy-land | Markdown source: README.md | SHA: 8096fb46c71d804be129f261958f483efd821bae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~hs
fantasy-land/contramap :: Contravariant f => f a ~> (b -> a) -> f b
~~~

Source: [0877-helmetjs-helmet.md](markdown-export/0877-helmetjs-helmet.md#L79) | Repository: helmetjs/helmet | Repository URL: https://github.com/helmetjs/helmet | Markdown source: README.md | SHA: f585ac8e140bc308ddb4ceb029321898f9aa8cd8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~http
Content-Security-Policy: default-src 'self';base-uri 'self';font-src 'self' https: data:;form-action 'self';frame-ancestors 'self';img-src 'self' data:;object-src 'none';script-src 'self';script-src-attr 'none';style-src 'self' https: 'unsafe-inline';upgrade-insecure-requests
~~~

Source: [0877-helmetjs-helmet.md](markdown-export/0877-helmetjs-helmet.md#L222) | Repository: helmetjs/helmet | Repository URL: https://github.com/helmetjs/helmet | Markdown source: README.md | SHA: f585ac8e140bc308ddb4ceb029321898f9aa8cd8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~http
Cross-Origin-Opener-Policy: same-origin
~~~

Source: [0877-helmetjs-helmet.md](markdown-export/0877-helmetjs-helmet.md#L259) | Repository: helmetjs/helmet | Repository URL: https://github.com/helmetjs/helmet | Markdown source: README.md | SHA: f585ac8e140bc308ddb4ceb029321898f9aa8cd8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~http
Cross-Origin-Resource-Policy: same-origin
~~~

Source: [0877-helmetjs-helmet.md](markdown-export/0877-helmetjs-helmet.md#L292) | Repository: helmetjs/helmet | Repository URL: https://github.com/helmetjs/helmet | Markdown source: README.md | SHA: f585ac8e140bc308ddb4ceb029321898f9aa8cd8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~http
Origin-Agent-Cluster: ?1
~~~

Source: [0877-helmetjs-helmet.md](markdown-export/0877-helmetjs-helmet.md#L324) | Repository: helmetjs/helmet | Repository URL: https://github.com/helmetjs/helmet | Markdown source: README.md | SHA: f585ac8e140bc308ddb4ceb029321898f9aa8cd8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~http
Referrer-Policy: no-referrer
~~~

Source: [0877-helmetjs-helmet.md](markdown-export/0877-helmetjs-helmet.md#L376) | Repository: helmetjs/helmet | Repository URL: https://github.com/helmetjs/helmet | Markdown source: README.md | SHA: f585ac8e140bc308ddb4ceb029321898f9aa8cd8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~http
Strict-Transport-Security: max-age=15552000; includeSubDomains
~~~

Source: [0877-helmetjs-helmet.md](markdown-export/0877-helmetjs-helmet.md#L443) | Repository: helmetjs/helmet | Repository URL: https://github.com/helmetjs/helmet | Markdown source: README.md | SHA: f585ac8e140bc308ddb4ceb029321898f9aa8cd8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~http
X-Content-Type-Options: nosniff
~~~

Source: [0877-helmetjs-helmet.md](markdown-export/0877-helmetjs-helmet.md#L475) | Repository: helmetjs/helmet | Repository URL: https://github.com/helmetjs/helmet | Markdown source: README.md | SHA: f585ac8e140bc308ddb4ceb029321898f9aa8cd8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~http
X-DNS-Prefetch-Control: off
~~~

Source: [0877-helmetjs-helmet.md](markdown-export/0877-helmetjs-helmet.md#L525) | Repository: helmetjs/helmet | Repository URL: https://github.com/helmetjs/helmet | Markdown source: README.md | SHA: f585ac8e140bc308ddb4ceb029321898f9aa8cd8 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~http
X-Download-Options: noopen
~~~

Source: [0886-alangpierce-sucrase.md](markdown-export/0886-alangpierce-sucrase.md#L51) | Repository: alangpierce/sucrase | Repository URL: https://github.com/alangpierce/sucrase | Markdown source: README.md | SHA: c45138a3f729bd17aece0a7d3ad6c36c36f5282f | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~text
            Time            Speed
Sucrase     0.57 seconds    636975 lines per second
swc         1.19 seconds    304526 lines per second
esbuild     1.45 seconds    248692 lines per second
TypeScript  8.98 seconds    40240 lines per second
Babel       9.18 seconds    39366 lines per second
~~~

Source: [0895-Tapadoo-Alerter.md](markdown-export/0895-Tapadoo-Alerter.md#L19) | Repository: Tapadoo/Alerter | Repository URL: https://github.com/Tapadoo/Alerter | Markdown source: README.md | SHA: 9bd4146afbe772e2ee4ee0200515b936981f6fff | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~groovy
allprojects {
 repositories {
    maven { url "https://jitpack.io" }
 }
}
~~~

Source: [0895-Tapadoo-Alerter.md](markdown-export/0895-Tapadoo-Alerter.md#L29) | Repository: Tapadoo/Alerter | Repository URL: https://github.com/Tapadoo/Alerter | Markdown source: README.md | SHA: 9bd4146afbe772e2ee4ee0200515b936981f6fff | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~groovy
dependencies {
    implementation 'com.github.tapadoo:alerter:$current-version'
}
~~~

Source: [0895-Tapadoo-Alerter.md](markdown-export/0895-Tapadoo-Alerter.md#L41) | Repository: Tapadoo/Alerter | Repository URL: https://github.com/Tapadoo/Alerter | Markdown source: README.md | SHA: 9bd4146afbe772e2ee4ee0200515b936981f6fff | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~kotlin
Alerter.create(this@DemoActivity)
       .setTitle("Alert Title")
       .setText("Alert text...")
       .show()
~~~

Source: [0895-Tapadoo-Alerter.md](markdown-export/0895-Tapadoo-Alerter.md#L50) | Repository: Tapadoo/Alerter | Repository URL: https://github.com/Tapadoo/Alerter | Markdown source: README.md | SHA: 9bd4146afbe772e2ee4ee0200515b936981f6fff | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~kotlin
Alerter.create(activity)
       .setTitle("Alert Title")
       .setText("Alert text...")
       .show()
~~~

Source: [0895-Tapadoo-Alerter.md](markdown-export/0895-Tapadoo-Alerter.md#L60) | Repository: Tapadoo/Alerter | Repository URL: https://github.com/Tapadoo/Alerter | Markdown source: README.md | SHA: 9bd4146afbe772e2ee4ee0200515b936981f6fff | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~kotlin
Alerter.isShowing()
~~~

Source: [0895-Tapadoo-Alerter.md](markdown-export/0895-Tapadoo-Alerter.md#L66) | Repository: Tapadoo/Alerter | Repository URL: https://github.com/Tapadoo/Alerter | Markdown source: README.md | SHA: 9bd4146afbe772e2ee4ee0200515b936981f6fff | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~kotlin
Alerter.hide()
~~~

Source: [0895-Tapadoo-Alerter.md](markdown-export/0895-Tapadoo-Alerter.md#L74) | Repository: Tapadoo/Alerter | Repository URL: https://github.com/Tapadoo/Alerter | Markdown source: README.md | SHA: 9bd4146afbe772e2ee4ee0200515b936981f6fff | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~kotlin
Alerter.create(this@DemoActivity)
       .setTitle("Alert Title")
       .setText("Alert text...")
       .setBackgroundColorRes(R.color.colorAccent) // or setBackgroundColorInt(Color.CYAN)
       .show()
~~~

Source: [0895-Tapadoo-Alerter.md](markdown-export/0895-Tapadoo-Alerter.md#L86) | Repository: Tapadoo/Alerter | Repository URL: https://github.com/Tapadoo/Alerter | Markdown source: README.md | SHA: 9bd4146afbe772e2ee4ee0200515b936981f6fff | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~kotlin
Alerter.create(this@DemoActivity)
       .setText("Alert text...")
       .setIcon(R.drawable.alerter_ic_mail_outline)
       .setIconColorFilter(0) // Optional - Removes white tint
       .setIconSize(R.dimen.custom_icon_size) // Optional - default is 38dp
       .show()
~~~

Source: [0895-Tapadoo-Alerter.md](markdown-export/0895-Tapadoo-Alerter.md#L99) | Repository: Tapadoo/Alerter | Repository URL: https://github.com/Tapadoo/Alerter | Markdown source: README.md | SHA: 9bd4146afbe772e2ee4ee0200515b936981f6fff | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~kotlin
Alerter.create(this@DemoActivity)
       .setTitle("Alert Title")
       .setText("Alert text...")
       .setDuration(10000)
       .show()
~~~

Source: [0895-Tapadoo-Alerter.md](markdown-export/0895-Tapadoo-Alerter.md#L109) | Repository: Tapadoo/Alerter | Repository URL: https://github.com/Tapadoo/Alerter | Markdown source: README.md | SHA: 9bd4146afbe772e2ee4ee0200515b936981f6fff | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~kotlin
Alerter.create(this@DemoActivity)
       .setText("Alert text...")
       .show()
~~~

Source: [0895-Tapadoo-Alerter.md](markdown-export/0895-Tapadoo-Alerter.md#L119) | Repository: Tapadoo/Alerter | Repository URL: https://github.com/Tapadoo/Alerter | Markdown source: README.md | SHA: 9bd4146afbe772e2ee4ee0200515b936981f6fff | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~kotlin
 Alerter.create(this@DemoActivity)
        .setTitle("Alert Title")
        .setText("Alert text...")
        .setDuration(10000)
        .setOnClickListener(View.OnClickListener {
            Toast.makeText(this@DemoActivity, "OnClick Called", Toast.LENGTH_LONG).show();
        })
        .show()
~~~

Source: [0895-Tapadoo-Alerter.md](markdown-export/0895-Tapadoo-Alerter.md#L134) | Repository: Tapadoo/Alerter | Repository URL: https://github.com/Tapadoo/Alerter | Markdown source: README.md | SHA: 9bd4146afbe772e2ee4ee0200515b936981f6fff | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~kotlin
 Alerter.create(this@DemoActivity)
        .setTitle("Alert Title")
        .setText("The alert scales to accommodate larger bodies of text. " +
                 "The alert scales to accommodate larger bodies of text. " +
                 "The alert scales to accommodate larger bodies of text.")
        .show()
~~~

Source: [0901-scenee-FloatingPanel.md](markdown-export/0901-scenee-FloatingPanel.md#L111) | Repository: scenee/FloatingPanel | Repository URL: https://github.com/scenee/FloatingPanel | Markdown source: README.md | SHA: 604e693996c6ef6f2f58cb7c398ad95170c53513 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ogdl
github "scenee/FloatingPanel"
~~~

Source: [0905-ant-design-blazor-ant-design-blazor.md](markdown-export/0905-ant-design-blazor-ant-design-blazor.md#L159) | Repository: ant-design-blazor/ant-design-blazor | Repository URL: https://github.com/ant-design-blazor/ant-design-blazor | Markdown source: README.md | SHA: 84f4f7c68b384c0c003501b55e31b3bf615f055e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~razor
<Button Type="@ButtonType.Primary">Hello World!</Button>
~~~

Source: [0908-goadesign-goa.md](markdown-export/0908-goadesign-goa.md#L197) | Repository: goadesign/goa | Repository URL: https://github.com/goadesign/goa | Markdown source: README.md | SHA: 061de82c7e3102201858de4a46fe1009f30580ae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~text
gen
├── calc
│   ├── client.go
│   ├── endpoints.go
│   └── service.go
└── http
    ├── calc
    │   ├── client
    │   │   ├── cli.go
    │   │   ├── client.go
    │   │   ├── encode_decode.go
    │   │   ├── paths.go
    │   │   └── types.go
    │   └── server
    │       ├── encode_decode.go
    │       ├── paths.go
    │       ├── server.go
    │       └── types.go
    ├── cli
    │   └── calc
    │       └── cli.go
    ├── openapi.json
    └── openapi.yaml

7 directories, 15 files
~~~

Source: [0908-goadesign-goa.md](markdown-export/0908-goadesign-goa.md#L236) | Repository: goadesign/goa | Repository URL: https://github.com/goadesign/goa | Markdown source: README.md | SHA: 061de82c7e3102201858de4a46fe1009f30580ae | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~text
goa example calcsvc/design

calc.go
cmd/calc-cli/http.go
cmd/calc-cli/main.go
cmd/calc/http.go
cmd/calc/main.go
~~~

Source: [0915-una-CSSgram.md](markdown-export/0915-una-CSSgram.md#L96) | Repository: una/CSSgram | Repository URL: https://github.com/una/CSSgram | Markdown source: README.md | SHA: 95a7add7d5712db020f3866351c81a3acebe3133 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~sass
// Sass
.viz--beautiful {
  @extend %aden;
}
~~~

Source: [0926-p-christ-Deep-Reinforcement-Learning-Algorithms-with-PyTorch.md](markdown-export/0926-p-christ-Deep-Reinforcement-Learning-Algorithms-with-PyTorch.md#L104) | Repository: p-christ/Deep-Reinforcement-Learning-Algorithms-with-PyTorch | Repository URL: https://github.com/p-christ/Deep-Reinforcement-Learning-Algorithms-with-PyTorch | Markdown source: README.md | SHA: 8fb8eb887701b4112d974102ba7878062378d693 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~commandline
git clone https://github.com/p-christ/Deep_RL_Implementations.git
cd Deep_RL_Implementations

conda create --name myenvname
y
conda activate myenvname

pip3 install -r requirements.txt

python results/Cart_Pole.py
~~~

Source: [0951-tsconfig-bases.md](markdown-export/0951-tsconfig-bases.md#L415) | Repository: tsconfig/bases | Repository URL: https://github.com/tsconfig/bases | Markdown source: README.md | SHA: 2a4d636205c104b51a1d11afdc16f0dabfd8884e | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~jsonc
// tsconfig.json
{
  "extends": ["@tsconfig/strictest/tsconfig", "@tsconfig/node18/tsconfig"]
}
~~~

Source: [0961-turanszkij-WickedEngine.md](markdown-export/0961-turanszkij-WickedEngine.md#L94) | Repository: turanszkij/WickedEngine | Repository URL: https://github.com/turanszkij/WickedEngine | Markdown source: README.md | SHA: a0bfe8af5ed28cff122906d7d0803c23772ecabe | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cpp
// Include engine headers:
#include "WickedEngine.h"

// Create the Wicked Engine application:
wi::Application application;

// Assign window that you will render to:
application.SetWindow(hWnd);

// Run the application:
while(true) {
   application.Run(); 
}
~~~

Source: [0961-turanszkij-WickedEngine.md](markdown-export/0961-turanszkij-WickedEngine.md#L111) | Repository: turanszkij/WickedEngine | Repository URL: https://github.com/turanszkij/WickedEngine | Markdown source: README.md | SHA: a0bfe8af5ed28cff122906d7d0803c23772ecabe | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cpp
application.Initialize(); // application will start initializing at this point (asynchronously). If you start calling engine functionality immediately before application.Run() gets called, then you must first initialize the application yourself.

wi::initializer::InitializeComponentsImmediate(); // (Optional) allows to initialize all components immediately and block the application until finished. Otherwise the initialization will take place at the first application.Run() asynchronously. This is useful if you want to start using other parts of the engine before application.Run() is called.

wi::RenderPath3D myGame; // Declare a game screen component, aka "RenderPath" (you could also override its Update(), Render() etc. functions). 
application.ActivatePath(&myGame); // Register your game to the application. It will call Start(), Update(), Render(), etc. from now on...

wi::scene::LoadModel("myModel.wiscene"); // Simply load a model into the current global scene
wi::scene::GetScene(); // Get the current global scene

wi::scene::Scene scene2; // create a separate scene
wi::scene::LoadModel(scene2, "myModel2.wiscene"); // Load model into a separate scene
wi::scene::GetScene().Merge(scene2); // Combine separate scene with global scene

myGame.setFXAAEnabled(true); // You can enable post process effects this way...

wi::RenderPath2D myMenuScreen; // This is an other render path, but now a simple 2D one. It can only render 2D graphics by default (like a menu for example)
application.ActivatePath(&myMenuScreen); // activate the menu, the previous path (myGame) will be stopped

wi::Sprite mySprite("image.png"); // There are many utilities, such as a "sprite" helper class
myMenuScreen.AddSprite(&mySprite); // The 2D render path is ready to handle sprite and font rendering for you

wi::audio::Sound mySound;
wi::audio::CreateSound("explosion.wav", &mySound); // Loads a sound file
wi::audio::SoundInstance mySoundInstance;
wi::audio::CreateSoundInstance(&mySound, &mySoundInstance); // Instances the sound file, it can be played now
wi::audio::Play(&mySoundInstance); // Play the sound instance
wi::audio::SetVolume(0.6, &mySoundInstance); // Set the volume of this soundinstance
wi::audio::SetVolume(0.2); // Set the master volume

if (wi::input::Press(wi::input::KEYBOARD_BUTTON_SPACE)) { wi::audio::Stop(&mySoundInstance); } // You can check if a button is pressed or not (this only triggers once)
if (wi::input::Down(wi::input::KEYBOARD_BUTTON_SPACE)) { wi::audio::Play(&mySoundInstance); } // You can check if a button is pushed down or not (this triggers repeatedly)
~~~

Source: [0962-mob-sakai-UIEffect.md](markdown-export/0962-mob-sakai-UIEffect.md#L134) | Repository: mob-sakai/UIEffect | Repository URL: https://github.com/mob-sakai/UIEffect | Markdown source: README.md | SHA: a42cff187aca2540bd0c5c68e00b12d008dd0294 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cs
var uieffect = gameObject.AddComponent<UIEffect>();
uieffect.effectMode = EffectMode.Grayscale;
uieffect.effectFactor = 0.85f;
uieffect.colorMode = ColorMode.Add;
uieffect.effectColor = Color.white;
uieffect.colorFactor = 0.1f;
uieffect.blurMode = BlurMode.FastBlur;
uieffect.blurFactor = 1;
~~~

Source: [0964-tengbao-vanta.md](markdown-export/0964-tengbao-vanta.md#L150) | Repository: tengbao/vanta | Repository URL: https://github.com/tengbao/vanta | Markdown source: README.md | SHA: 1039d2ca7a3072e39e2799798ab69e84a5c924da | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~vue
<template>
  <div ref='vantaRef'>
    Foreground content here
  </div>
</template>

<script>
import BIRDS from 'vanta/dist/vanta.birds.min'
// Make sure window.THREE is defined, e.g. by including three.min.js in the document head using a <script> tag

export default {
  mounted() {
    this.vantaEffect = BIRDS({
      el: this.$refs.vantaRef
    })
  },
  beforeDestroy() {
    if (this.vantaEffect) {
      this.vantaEffect.destroy()
    }
  }
}
</script>
~~~

Source: [0978-dherault-serverless-offline.md](markdown-export/0978-dherault-serverless-offline.md#L88) | Repository: dherault/serverless-offline | Repository URL: https://github.com/dherault/serverless-offline | Markdown source: README.md | SHA: 78a202a59208d12c53df94c3082a2a27bb446e67 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yml
plugins:
  - serverless-offline
~~~

Source: [0978-dherault-serverless-offline.md](markdown-export/0978-dherault-serverless-offline.md#L244) | Repository: dherault/serverless-offline | Repository URL: https://github.com/dherault/serverless-offline | Markdown source: README.md | SHA: 78a202a59208d12c53df94c3082a2a27bb446e67 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yml
custom:
  serverless-offline:
    httpsProtocol: 'dev-certs'
    httpPort: 4000
      foo: 'bar'
~~~

Source: [0978-dherault-serverless-offline.md](markdown-export/0978-dherault-serverless-offline.md#L412) | Repository: dherault/serverless-offline | Repository URL: https://github.com/dherault/serverless-offline | Markdown source: README.md | SHA: 78a202a59208d12c53df94c3082a2a27bb446e67 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yml
custom:
  serverless-offline:
    useDocker: true
~~~

Source: [0978-dherault-serverless-offline.md](markdown-export/0978-dherault-serverless-offline.md#L676) | Repository: dherault/serverless-offline | Repository URL: https://github.com/dherault/serverless-offline | Markdown source: README.md | SHA: 78a202a59208d12c53df94c3082a2a27bb446e67 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yml
custom:
  serverless-offline:
    resourceRoutes: true
~~~

Source: [0978-dherault-serverless-offline.md](markdown-export/0978-dherault-serverless-offline.md#L684) | Repository: dherault/serverless-offline | Repository URL: https://github.com/dherault/serverless-offline | Markdown source: README.md | SHA: 78a202a59208d12c53df94c3082a2a27bb446e67 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yml
    YourCloudFormationMethodId:
      Properties:
        ......
        Integration:
          Type: HTTP_PROXY
          Uri: 'https://s3-${self:custom.region}.amazonaws.com/${self:custom.yourBucketName}/{proxy}'
          ......
      Type: AWS::ApiGateway::Method
~~~

Source: [0978-dherault-serverless-offline.md](markdown-export/0978-dherault-serverless-offline.md#L695) | Repository: dherault/serverless-offline | Repository URL: https://github.com/dherault/serverless-offline | Markdown source: README.md | SHA: 78a202a59208d12c53df94c3082a2a27bb446e67 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yml
custom:
  serverless-offline:
    resourceRoutes:
      YourCloudFormationMethodId:
        Uri: "http://localhost:3001/assets/{proxy}"
~~~

Source: [0978-dherault-serverless-offline.md](markdown-export/0978-dherault-serverless-offline.md#L834) | Repository: dherault/serverless-offline | Repository URL: https://github.com/dherault/serverless-offline | Markdown source: README.md | SHA: 78a202a59208d12c53df94c3082a2a27bb446e67 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yml
plugins:
  - serverless-middleware # modifies some of your handler based on configuration
  - serverless-webpack # package your javascript handlers using webpack
  - serverless-dynamodb # adds a local dynamo db
  - serverless-offline # runs last so your code has been pre-processed and dynamo is ready
~~~

Source: [0980-flashlight-flashlight.md](markdown-export/0980-flashlight-flashlight.md#L46) | Repository: flashlight/flashlight | Repository URL: https://github.com/flashlight/flashlight | Markdown source: README.md | SHA: baf4cfe280fbae2d7d5a9365d381406e60d3ad21 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c++
#include <flashlight/fl/flashlight.h>

Sequential model;

model.add(View(fl::Shape({IM_DIM, IM_DIM, 1, -1})));
model.add(Conv2D(
    1 /* input channels */,
    32 /* output channels */,
    5 /* kernel width */,
    5 /* kernel height */,
    1 /* stride x */,
    1 /* stride y */,
    PaddingMode::SAME; /* padding mode */,
    PaddingMode::SAME; /* padding mode */));
model.add(ReLU());
model.add(Pool2D(
    2 /* kernel width */,
    2 /* kernel height */,
    2 /* stride x */,
    2 /* stride y */));
model.add(Conv2D(32, 64, 5, 5, 1, 1, PaddingMode::SAME, PaddingMode::SAME));
model.add(ReLU());
model.add(Pool2D(2, 2, 2, 2));
model.add(View(fl::Shape({7 * 7 * 64, -1})));
model.add(Linear(7 * 7 * 64, 1024));
model.add(ReLU());
model.add(Dropout(0.5));
model.add(Linear(1024, 10));
model.add(LogSoftmax());
~~~

Source: [0980-flashlight-flashlight.md](markdown-export/0980-flashlight-flashlight.md#L79) | Repository: flashlight/flashlight | Repository URL: https://github.com/flashlight/flashlight | Markdown source: README.md | SHA: baf4cfe280fbae2d7d5a9365d381406e60d3ad21 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c++
auto output = model.forward(input);
auto loss = categoricalCrossEntropy(output, target);
loss.backward();
~~~

Source: [0980-flashlight-flashlight.md](markdown-export/0980-flashlight-flashlight.md#L93) | Repository: flashlight/flashlight | Repository URL: https://github.com/flashlight/flashlight | Markdown source: README.md | SHA: baf4cfe280fbae2d7d5a9365d381406e60d3ad21 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c++
auto A = Variable(fl::rand({1000, 1000}), true /* calcGrad */);
auto B = 2.0 * A;
auto C = 1.0 + B;
auto D = log(C);
D.backward(); // populates A.grad() along with gradients for B, C, and D.
~~~

Source: [0980-flashlight-flashlight.md](markdown-export/0980-flashlight-flashlight.md#L430) | Repository: flashlight/flashlight | Repository URL: https://github.com/flashlight/flashlight | Markdown source: README.md | SHA: baf4cfe280fbae2d7d5a9365d381406e60d3ad21 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~c++
#include <iostream>

#include <flashlight/fl/flashlight.h>

int main() {
  fl::init();
  fl::Variable v(fl::full({1}, 1.), true);
  auto result = v + 10;
  std::cout << "Tensor value is " << result.tensor() << std::endl; // 11.000
  return 0;
}
~~~

Source: [0980-flashlight-flashlight.md](markdown-export/0980-flashlight-flashlight.md#L446) | Repository: flashlight/flashlight | Repository URL: https://github.com/flashlight/flashlight | Markdown source: README.md | SHA: baf4cfe280fbae2d7d5a9365d381406e60d3ad21 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~cmake
cmake_minimum_required(VERSION 3.10)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

add_executable(myProject project.cpp)

find_package(flashlight CONFIG REQUIRED)
target_link_libraries(myProject PRIVATE flashlight::flashlight)
~~~

Source: [0981-binpash-try.md](markdown-export/0981-binpash-try.md#L56) | Repository: binpash/try | Repository URL: https://github.com/binpash/try | Markdown source: README.md | SHA: 5700820ad6ff5530e81949ea85ba3ba8f3ff3b29 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ShellSession
$ git clone https://github.com/binpash/try.git
~~~

Source: [0981-binpash-try.md](markdown-export/0981-binpash-try.md#L64) | Repository: binpash/try | Repository URL: https://github.com/binpash/try | Markdown source: README.md | SHA: 5700820ad6ff5530e81949ea85ba3ba8f3ff3b29 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~shellsession
yay -S try
~~~

Source: [0981-binpash-try.md](markdown-export/0981-binpash-try.md#L70) | Repository: binpash/try | Repository URL: https://github.com/binpash/try | Markdown source: README.md | SHA: 5700820ad6ff5530e81949ea85ba3ba8f3ff3b29 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~shellsession
git clone https://aur.archlinux.org/try.git
cd try
makepkg -sic
~~~

Source: [0981-binpash-try.md](markdown-export/0981-binpash-try.md#L80) | Repository: binpash/try | Repository URL: https://github.com/binpash/try | Markdown source: README.md | SHA: 5700820ad6ff5530e81949ea85ba3ba8f3ff3b29 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ShellSession
$ try pip3 install libdash
... # output continued below
~~~

Source: [0981-binpash-try.md](markdown-export/0981-binpash-try.md#L87) | Repository: binpash/try | Repository URL: https://github.com/binpash/try | Markdown source: README.md | SHA: 5700820ad6ff5530e81949ea85ba3ba8f3ff3b29 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ShellSession
...
Defaulting to user installation because normal site-packages is not writeable
Collecting libdash
  Downloading libdash-0.3.1-cp310-cp310-manylinux_2_17_x86_64.manylinux2014_x86_64.whl (254 kB)
     ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 254.6/254.6 KB 2.1 MB/s eta 0:00:00
Installing collected packages: libdash
Successfully installed libdash-0.3.1
WARNING: Running pip as the 'root' user can result in broken permissions and conflicting behaviour with the system package manager. It is recommended to use a virtual environment instead: https://pip.pypa.io/warnings/venv

Changes detected in the following files:

/tmp/tmp.zHCkY9jtIT/upperdir/home/gliargovas/.local/lib/python3.10/site-packages/libdash/ast.py (modified/added)
/tmp/tmp.zHCkY9jtIT/upperdir/home/gliargovas/.local/lib/python3.10/site-packages/libdash/_dash.py (modified/added)
/tmp/tmp.zHCkY9jtIT/upperdir/home/gliargovas/.local/lib/python3.10/site-packages/libdash/__init__.py (modified/added)
/tmp/tmp.zHCkY9jtIT/upperdir/home/gliargovas/.local/lib/python3.10/site-packages/libdash/__pycache__/printer.cpython-310.pyc (modified/added)
/tmp/tmp.zHCkY9jtIT/upperdir/home/gliargovas/.local/lib/python3.10/site-packages/libdash/__pycache__/ast.cpython-310.pyc (modified/added)
<snip>

Commit these changes? [y/N] y
~~~

Source: [0981-binpash-try.md](markdown-export/0981-binpash-try.md#L111) | Repository: binpash/try | Repository URL: https://github.com/binpash/try | Markdown source: README.md | SHA: 5700820ad6ff5530e81949ea85ba3ba8f3ff3b29 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ShellSession
$ try -n "curl https://sh.rustup.rs | sh"
/tmp/tmp.uCThKq7LBK
~~~

Source: [0981-binpash-try.md](markdown-export/0981-binpash-try.md#L118) | Repository: binpash/try | Repository URL: https://github.com/binpash/try | Markdown source: README.md | SHA: 5700820ad6ff5530e81949ea85ba3ba8f3ff3b29 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ShellSession
$ mkdir rustup-sandbox
$ try -D rustup-sandbox "curl https://sh.rustup.rs | sh"
$ ls rustup-sandbox
temproot  upperdir  workdir
~~~

Source: [0981-binpash-try.md](markdown-export/0981-binpash-try.md#L129) | Repository: binpash/try | Repository URL: https://github.com/binpash/try | Markdown source: README.md | SHA: 5700820ad6ff5530e81949ea85ba3ba8f3ff3b29 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ShellSession
~/try/rustup-sandbox/upperdir$ du -hs .
1.2G    .
~~~

Source: [0981-binpash-try.md](markdown-export/0981-binpash-try.md#L136) | Repository: binpash/try | Repository URL: https://github.com/binpash/try | Markdown source: README.md | SHA: 5700820ad6ff5530e81949ea85ba3ba8f3ff3b29 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ShellSession
$ try summary rustup-sandbox/ | head

Changes detected in the following files:

rustup-sandbox//upperdir/home/ubuntu/.profile (modified/added)
rustup-sandbox//upperdir/home/ubuntu/.bashrc (modified/added)
rustup-sandbox//upperdir/home/ubuntu/.rustup/update-hashes/stable-x86_64-unknown-linux-gnu (modified/added)
rustup-sandbox//upperdir/home/ubuntu/.rustup/settings.toml (modified/added)
rustup-sandbox//upperdir/home/ubuntu/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/lib/libstd-8389830094602f5a.so (modified/added)
rustup-sandbox//upperdir/home/ubuntu/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/lib/rustlib/etc/lldb_commands (modified/added)
rustup-sandbox//upperdir/home/ubuntu/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/lib/rustlib/etc/gdb_lookup.py (modified/added)
~~~

Source: [0981-binpash-try.md](markdown-export/0981-binpash-try.md#L152) | Repository: binpash/try | Repository URL: https://github.com/binpash/try | Markdown source: README.md | SHA: 5700820ad6ff5530e81949ea85ba3ba8f3ff3b29 | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ShellSession
$ try commit rustup-sandbox
~~~

Source: [0983-di-sukharev-opencommit.md](markdown-export/0983-di-sukharev-opencommit.md#L65) | Repository: di-sukharev/opencommit | Repository URL: https://github.com/di-sukharev/opencommit | Markdown source: README.md | SHA: a08a3ac42af74b94d8ed9a468102083146b88cba | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~env
OCO_OPENAI_API_KEY=<your OpenAI API token>
OCO_OPENAI_MAX_TOKENS=<max response tokens from OpenAI API>
OCO_OPENAI_BASE_PATH=<may be used to set proxy path to OpenAI api>
OCO_DESCRIPTION=<postface a message with ~3 sentences description of the changes>
OCO_EMOJI=<boolean, add GitMoji>
OCO_MODEL=<either 'gpt-4', 'gpt-3.5-turbo-16k' (default), 'gpt-3.5-turbo-0613' or 'gpt-3.5-turbo'>
OCO_LANGUAGE=<locale, scroll to the bottom to see options>
OCO_MESSAGE_TEMPLATE_PLACEHOLDER=<message template placeholder, default: '$msg'>
OCO_PROMPT_MODULE=<either conventional-commit or @commitlint, default: conventional-commit>
~~~

Source: [0983-di-sukharev-opencommit.md](markdown-export/0983-di-sukharev-opencommit.md#L237) | Repository: di-sukharev/opencommit | Repository URL: https://github.com/di-sukharev/opencommit | Markdown source: README.md | SHA: a08a3ac42af74b94d8ed9a468102083146b88cba | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~ignorelang
path/to/large-asset.zip
**/*.jpg
~~~

Source: [0983-di-sukharev-opencommit.md](markdown-export/0983-di-sukharev-opencommit.md#L279) | Repository: di-sukharev/opencommit | Repository URL: https://github.com/di-sukharev/opencommit | Markdown source: README.md | SHA: a08a3ac42af74b94d8ed9a468102083146b88cba | License key: mit | License name: MIT License | License URL: https://api.github.com/licenses/mit

~~~yml
name: 'OpenCommit Action'

on:
  push:
    # this list of branches is often enough,
    # but you may still ignore other public branches
    branches-ignore: [main master dev development release]

jobs:
  opencommit:
    timeout-minutes: 10
    name: OpenCommit
    runs-on: ubuntu-latest
    permissions: write-all
    steps:
      - name: Setup Node.js Environment
        uses: actions/setup-node@v2
        with:
          node-version: '16'
      - uses: actions/checkout@v3
        with:
          fetch-depth: 0
      - uses: di-sukharev/opencommit@github-action-v1.0.4
        with:
          GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}

        env:
          # set openAI api key in repo actions secrets,
          # for openAI keys go to: https://platform.openai.com/account/api-keys
          # for repo secret go to: <your_repo_url>/settings/secrets/actions
          OCO_OPENAI_API_KEY: ${{ secrets.OCO_OPENAI_API_KEY }}

          # customization
          OCO_OPENAI_MAX_TOKENS: 500
          OCO_OPENAI_BASE_PATH: ''
          OCO_DESCRIPTION: false
          OCO_EMOJI: false
          OCO_MODEL: gpt-3.5-turbo-16k
          OCO_LANGUAGE: en
          OCO_PROMPT_MODULE: conventional-commit
~~~
