import fs from './fs.js';

export default (data) => {
    const RUNTIME_DIR = process.env.LOGS_RUNTIME_DIR || './app/logs/runtime';

    let date = new Date();
    let name = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}.log`;
    let time = `${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}:${String(date.getSeconds()).padStart(2, '0')}`;
    let entry = `[${time}] ${data}\n`;

    fs.ensure(RUNTIME_DIR);
    fs.appendFile(`${RUNTIME_DIR}/${name}`, entry, (err) => {
        if (err) console.error("Failed to write log:", err);
    });
};