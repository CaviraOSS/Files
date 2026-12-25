import colors from './colors.js';
import fs from './fs.js';

const LOGS_RUNTIME_DIR = process.env.LOGS_RUNTIME_DIR || './app/logs/runtime';
const LOGS_ERRORS_DIR = process.env.LOGS_ERRORS_DIR || './app/logs/errors';

fs.ensure(LOGS_RUNTIME_DIR);
fs.ensure(LOGS_ERRORS_DIR);

export default (OG) => {
  return {
    log: (message, ...args) => log(OG, message, ...args),
    error: (message, msg2, ...args) => error(message, msg2, ...args),
    clear: OG.clear
  }
};

function log(OG, message, ...args) {
  let date = new Date();
  const LOG_FILE = `${LOGS_RUNTIME_DIR}/${getName(date)}.log`
  const singleLineMessage = String(message + " " + args.join(' ')).replace(/[\r\n]+/g, ' ');
  let time = `${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}:${String(date.getSeconds()).padStart(2, '0')}:${String(date.getMilliseconds()).padStart(3, '0')}`;
  fs.appendFileSync(LOG_FILE, `[${time}] ${singleLineMessage}\n`);
  typeof message === 'object' ? message = JSON.stringify(message) : message = String(message);
  OG.log(`${colors.gray(`[${formatDate(date, true)}]`)} ${colors.cyan(`${process.env.PUBLIC_APP_NAME}:`)} ${message} ${args.map(arg => {
    if (typeof arg === 'object') return JSON.stringify(arg);
    return String(arg);
  }).join(' ')}`);
}

function error(message, msg2, ...args) {
  const date = new Date();
  let stack;
  let initiator = 'unknown';
  try {
    stack = new Error().stack.split('\n');
    if (stack.length > 2) {
      let callerLine = stack[2];
      let match = callerLine.match(/\((.*):(\d+):(\d+)\)/) || callerLine.match(/at (.*):(\d+):(\d+)/);
      if (match) {
        initiator = match[1].replace(process.cwd(), '').replace(/\\/g, '/');
        if (initiator.startsWith('/')) initiator = initiator.substring(1);
        initiator += `:${match[2]}:${match[3]}`;
      } else {
        initiator = callerLine.trim();
      }
    }
  } catch (e) { }
  stack = stack ? stack.map(line => {
    let cleanLine = line.trim();
    if (cleanLine === "Error") return null;
    let match = cleanLine.match(/\((.*):(\d+):(\d+)\)/) || cleanLine.match(/at (.*):(\d+):(\d+)/);
    if (match) {
      return `${match[1].replace(process.cwd(), '').replace(/\\/g, '/')}:${match[2]}:${match[3]}`;
    }
    return cleanLine;
  }).filter(Boolean).join(', ') : ''
  const LOG_FILE = `${LOGS_ERRORS_DIR}/${getName(date)}.log`
  typeof message === 'object' ? message = JSON.stringify(message) : message = String(message);
  let finalMsg = `${message}`

  if (msg2) {
    if (typeof msg2 !== 'string') {
      finalMsg += `${msg2?.message ? ` | ${msg2.message}` : ''}${msg2?.stack ? ` | ${msg2.stack}` : ''}`;
    } else {
      finalMsg += `${msg2}`;
    }
  }

  if (args) {
    if (Array.isArray(args) && args.length > 0) {
      finalMsg += ' ' + args.map(arg => {
        if (typeof arg === 'object') return JSON.stringify(arg);
        return String(arg);
      }).join(' ');
    }
  }

  finalMsg = finalMsg.replace(/[\r\n]+/g, ' ');
  let time = `${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}:${String(date.getSeconds()).padStart(2, '0')}:${String(date.getMilliseconds()).padStart(3, '0')}`;
  fs.appendFileSync(LOG_FILE, `[${time}] ${finalMsg} | ${initiator || ''} | ${stack}\n`);
}

function getName(date = new Date()) {
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`
}

function formatDate(a, b, c) {
  const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
  if (!b || b !== true) {
    return `${a.getDate().toString().padStart(2, '0')}-${months[a.getMonth()]}-${a.getFullYear()}`;
  } else {
    let year = c ? `-${a.getFullYear()}` : "";
    /* ${a.getDate().toString().padStart(2, '0')}-${months[a.getMonth()]}${year} */
    return `${a.getHours().toString().padStart(2, '0')}:${a.getMinutes().toString().padStart(2, '0')}:${a.getSeconds().toString().padStart(2, '0')}`;
  }
}